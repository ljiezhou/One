use std::collections::HashMap;
use std::env;
use std::io::{ErrorKind, Read, Write};
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use alacritty_terminal::event::{Event, EventListener, OnResize, WindowSize};
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::Config as TermConfig;
use alacritty_terminal::term::{Term, TermMode};
use alacritty_terminal::tty;
use alacritty_terminal::vte::ansi::{Processor, Rgb};
use crossbeam_channel::{Sender, unbounded};
use parking_lot::Mutex;

use crate::model::{TerminalId, TerminalStatus};
use crate::terminal::graphics::{GraphicsState, ImagePlacement, KittyStreamParser, StreamSegment};
use crate::terminal::platform;

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

enum PtyCmd {
    Input(Vec<u8>),
    Resize(WindowSize),
    Shutdown,
}

#[derive(Clone, Copy, Debug)]
pub struct SimpleTermSize {
    pub columns: usize,
    pub screen_lines: usize,
}

impl alacritty_terminal::grid::Dimensions for SimpleTermSize {
    fn total_lines(&self) -> usize {
        self.screen_lines
    }

    fn screen_lines(&self) -> usize {
        self.screen_lines
    }

    fn columns(&self) -> usize {
        self.columns
    }
}

pub struct SharedTerminalState {
    pub id: TerminalId,
    pub dirty: AtomicBool,
    pub wakeup_pending: AtomicBool,
    pub last_output_ms: AtomicU64,
    pub attention: AtomicBool,
    pub exited: AtomicBool,
    pub title: Mutex<Option<String>>,
    pub pending_clipboard: Mutex<Option<String>>,
    pty_sender: Mutex<Option<Sender<PtyCmd>>>,
    pub ui_wakeup_tx: Sender<TerminalId>,
    pub bg_rgb: (u8, u8, u8),
    pub fg_rgb: (u8, u8, u8),
    pub graphics: Mutex<GraphicsState>,
}

impl SharedTerminalState {
    fn notify_ui(&self) {
        self.dirty.store(true, Ordering::Release);
        if !self.wakeup_pending.swap(true, Ordering::AcqRel) {
            let _ = self.ui_wakeup_tx.try_send(self.id);
        }
    }
}

#[derive(Clone)]
pub struct OneEventListener {
    shared: Arc<SharedTerminalState>,
}

impl EventListener for OneEventListener {
    fn send_event(&self, event: Event) {
        match event {
            Event::Wakeup => {
                self.shared.last_output_ms.store(now_ms(), Ordering::Relaxed);
                self.shared.notify_ui();
            }
            Event::Title(title) => {
                *self.shared.title.lock() = Some(title);
                self.shared.notify_ui();
            }
            Event::ResetTitle => {
                *self.shared.title.lock() = None;
                self.shared.notify_ui();
            }
            Event::Bell => {
                self.shared.attention.store(true, Ordering::Relaxed);
                self.shared.notify_ui();
            }
            Event::PtyWrite(text) => {
                if let Some(sender) = self.shared.pty_sender.lock().as_ref() {
                    let _ = sender.send(PtyCmd::Input(text.into_bytes()));
                }
            }
            Event::ColorRequest(index, formatter) => {
                let rgb = match index {
                    // 256 = Foreground (OSC 10), 257 = Background (OSC 11), 258 = Cursor (OSC 12)
                    256 => Rgb {
                        r: self.shared.fg_rgb.0,
                        g: self.shared.fg_rgb.1,
                        b: self.shared.fg_rgb.2,
                    },
                    257 => Rgb {
                        r: self.shared.bg_rgb.0,
                        g: self.shared.bg_rgb.1,
                        b: self.shared.bg_rgb.2,
                    },
                    _ => Rgb {
                        r: 0x7a,
                        g: 0xa2,
                        b: 0xf7,
                    },
                };
                let response = formatter(rgb);
                if let Some(sender) = self.shared.pty_sender.lock().as_ref() {
                    let _ = sender.send(PtyCmd::Input(response.into_bytes()));
                }
            }
            Event::ClipboardStore(_, text) => {
                *self.shared.pending_clipboard.lock() = Some(text);
                self.shared.notify_ui();
            }
            Event::Exit | Event::ChildExit(_) => {
                self.shared.exited.store(true, Ordering::Relaxed);
                self.shared.notify_ui();
            }
            _ => {}
        }
    }
}

pub struct TerminalBackend {
    pub term: Arc<FairMutex<Term<OneEventListener>>>,
    pub shared: Arc<SharedTerminalState>,
    sender: Sender<PtyCmd>,
    shutdown: Arc<AtomicBool>,
    shell_pid: u32,
    cols: usize,
    rows: usize,
}

impl TerminalBackend {
    pub fn spawn(
        id: TerminalId,
        cwd: PathBuf,
        scrollback_lines: usize,
        bg_rgb: (u8, u8, u8),
        fg_rgb: (u8, u8, u8),
        ui_wakeup_tx: Sender<TerminalId>,
    ) -> std::io::Result<Self> {
        let initial_cols: usize = 100;
        let initial_rows: usize = 32;

        let shared = Arc::new(SharedTerminalState {
            id,
            dirty: AtomicBool::new(true),
            wakeup_pending: AtomicBool::new(false),
            last_output_ms: AtomicU64::new(0),
            attention: AtomicBool::new(false),
            exited: AtomicBool::new(false),
            title: Mutex::new(None),
            pending_clipboard: Mutex::new(None),
            pty_sender: Mutex::new(None),
            ui_wakeup_tx,
            bg_rgb,
            fg_rgb,
            graphics: Mutex::new(GraphicsState::new()),
        });

        let listener = OneEventListener {
            shared: shared.clone(),
        };

        let mut term_config = TermConfig::default();
        term_config.scrolling_history = scrollback_lines;

        let size = SimpleTermSize {
            columns: initial_cols,
            screen_lines: initial_rows,
        };
        let term = Arc::new(FairMutex::new(Term::new(term_config, &size, listener)));

        let working_directory = if cwd.is_dir() {
            Some(cwd)
        } else {
            dirs::home_dir()
        };

        let shell_program = env::var("SHELL")
            .ok()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "/bin/zsh".to_string());

        let mut env_vars = HashMap::new();
        env_vars.insert("TERM".to_string(), "xterm-256color".to_string());
        env_vars.insert("COLORTERM".to_string(), "truecolor".to_string());
        env_vars.insert("TERM_PROGRAM".to_string(), "One".to_string());
        if env::var("LANG").is_err() {
            env_vars.insert("LANG".to_string(), "en_US.UTF-8".to_string());
        }

        let pty_options = tty::Options {
            shell: Some(tty::Shell::new(shell_program, vec!["-l".to_string()])),
            working_directory,
            drain_on_exit: true,
            env: env_vars,
            #[cfg(target_os = "windows")]
            escape_args: false,
        };

        let window_size = WindowSize {
            num_lines: initial_rows as u16,
            num_cols: initial_cols as u16,
            cell_width: 8,
            cell_height: 18,
        };

        let mut pty = tty::new(&pty_options, window_size, 0)?;
        #[cfg(not(windows))]
        let shell_pid = pty.child().id();
        #[cfg(windows)]
        let shell_pid = 0;

        let mut reader_file = pty.file().try_clone()?;
        let (pty_cmd_tx, pty_cmd_rx) = unbounded::<PtyCmd>();
        *shared.pty_sender.lock() = Some(pty_cmd_tx.clone());

        let shutdown = Arc::new(AtomicBool::new(false));

        // 1. Writer & resize thread (owns `pty` so dropping it closes master fd & terminates child)
        let shutdown_writer = shutdown.clone();
        std::thread::Builder::new()
            .name(format!("one-pty-w-{}", id))
            .spawn(move || {
                while let Ok(cmd) = pty_cmd_rx.recv() {
                    match cmd {
                        PtyCmd::Input(bytes) => {
                            write_all_nonblocking(pty.file(), &bytes);
                        }
                        PtyCmd::Resize(ws) => {
                            pty.on_resize(ws);
                        }
                        PtyCmd::Shutdown => {
                            shutdown_writer.store(true, Ordering::Release);
                            break;
                        }
                    }
                }
                shutdown_writer.store(true, Ordering::Release);
            })?;

        // 2. Reader + Kitty Graphics APC intercept thread
        let term_reader = term.clone();
        let shared_reader = shared.clone();
        let shutdown_reader = shutdown.clone();
        let tx_reader = pty_cmd_tx.clone();
        std::thread::Builder::new()
            .name(format!("one-pty-r-{}", id))
            .spawn(move || {
                let mut processor: Processor = Processor::new();
                let mut kitty_parser = KittyStreamParser::new();
                let mut buf = [0u8; 65536];
                let fd = reader_file.as_raw_fd();
                let mut prev_alt_screen = false;

                while !shutdown_reader.load(Ordering::Acquire) {
                    let mut pfd = libc::pollfd {
                        fd,
                        events: libc::POLLIN,
                        revents: 0,
                    };
                    let ready = unsafe { libc::poll(&mut pfd, 1, 50) };
                    if ready < 0 {
                        let err = std::io::Error::last_os_error();
                        if err.kind() == ErrorKind::Interrupted {
                            continue;
                        }
                        break;
                    }
                    if ready == 0 {
                        continue;
                    }

                    let mut got_any = false;
                    let mut eof = false;

                    loop {
                        match reader_file.read(&mut buf) {
                            Ok(0) => {
                                eof = true;
                                break;
                            }
                            Ok(n) => {
                                got_any = true;
                                for seg in kitty_parser.feed(&buf[..n]) {
                                    match seg {
                                        StreamSegment::TerminalBytes(bytes) => {
                                            let mut t = term_reader.lock();
                                            processor.advance(&mut *t, &bytes);
                                            let now_alt = t.mode().contains(TermMode::ALT_SCREEN);
                                            drop(t);
                                            if prev_alt_screen && !now_alt {
                                                shared_reader
                                                    .graphics
                                                    .lock()
                                                    .clear_screen_placements(true);
                                            }
                                            prev_alt_screen = now_alt;
                                        }
                                        StreamSegment::KittyApc(payload) => {
                                            let (cursor_row, cursor_col, alt_screen) = {
                                                let t = term_reader.lock();
                                                let pt = t.grid().cursor.point;
                                                (
                                                    pt.line.0,
                                                    pt.column.0,
                                                    t.mode().contains(TermMode::ALT_SCREEN),
                                                )
                                            };
                                            let resp = shared_reader.graphics.lock().handle_command(
                                                &payload,
                                                cursor_row,
                                                cursor_col,
                                                alt_screen,
                                            );
                                            if let Some(reply) = resp {
                                                let _ = tx_reader.send(PtyCmd::Input(reply));
                                            }
                                        }
                                    }
                                }
                            }
                            Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                            Err(_) => {
                                eof = true;
                                break;
                            }
                        }
                    }

                    if got_any {
                        shared_reader.last_output_ms.store(now_ms(), Ordering::Relaxed);
                        shared_reader.notify_ui();
                    }
                    if eof || (pfd.revents & libc::POLLHUP != 0 && !got_any) {
                        shared_reader.exited.store(true, Ordering::Relaxed);
                        shared_reader.notify_ui();
                        break;
                    }
                }
            })?;

        Ok(Self {
            term,
            shared,
            sender: pty_cmd_tx,
            shutdown,
            shell_pid,
            cols: initial_cols,
            rows: initial_rows,
        })
    }

    pub fn write_bytes(&self, bytes: Vec<u8>) {
        if bytes.is_empty() {
            return;
        }
        self.clear_attention();
        let _ = self.sender.send(PtyCmd::Input(bytes));
    }

    pub fn resize(&mut self, cols: usize, rows: usize, cell_width: u16, cell_height: u16) {
        let cols = cols.max(2);
        let rows = rows.max(2);
        if cols == self.cols && rows == self.rows {
            return;
        }
        self.cols = cols;
        self.rows = rows;

        let size = SimpleTermSize {
            columns: cols,
            screen_lines: rows,
        };
        {
            let mut term = self.term.lock();
            term.resize(size);
        }
        let _ = self.sender.send(PtyCmd::Resize(WindowSize {
            num_lines: rows as u16,
            num_cols: cols as u16,
            cell_width: cell_width.max(1),
            cell_height: cell_height.max(1),
        }));
    }

    pub fn clear_attention(&self) {
        self.shared.attention.store(false, Ordering::Relaxed);
    }

    pub fn take_wakeup_flag(&self) -> bool {
        self.shared.wakeup_pending.store(false, Ordering::Release);
        self.shared.dirty.swap(false, Ordering::AcqRel)
    }

    pub fn take_pending_clipboard(&self) -> Option<String> {
        self.shared.pending_clipboard.lock().take()
    }

    pub fn latest_title(&self) -> Option<String> {
        self.shared.title.lock().clone()
    }

    pub fn current_cwd(&self) -> Option<PathBuf> {
        platform::get_process_cwd(self.shell_pid)
    }

    pub fn active_child_process(&self) -> Option<(u32, String)> {
        platform::get_active_child_process(self.shell_pid)
    }

    pub fn active_images(&self, alt_screen: bool) -> Vec<ImagePlacement> {
        self.shared.graphics.lock().placements_for_screen(alt_screen)
    }

    /// True when the PTY produced output within the last ~1.8s (AI CLIs stream / animate while working).
    pub fn is_recently_active(&self) -> bool {
        let last_ms = self.shared.last_output_ms.load(Ordering::Relaxed);
        last_ms > 0 && now_ms().saturating_sub(last_ms) < 1800
    }

    /// Inspect live status and optional active foreground process name.
    pub fn inspect_status(&self) -> (TerminalStatus, Option<String>) {
        if self.shared.exited.load(Ordering::Relaxed) {
            return (TerminalStatus::Exited, None);
        }
        let fg_proc = platform::get_active_child_process(self.shell_pid).map(|(_, name)| name);
        if self.shared.attention.load(Ordering::Relaxed) {
            return (TerminalStatus::Attention, fg_proc);
        }
        let last_ms = self.shared.last_output_ms.load(Ordering::Relaxed);
        let recently_active = last_ms > 0 && now_ms().saturating_sub(last_ms) < 1800;
        if recently_active || fg_proc.is_some() {
            (TerminalStatus::Running, fg_proc)
        } else {
            (TerminalStatus::Idle, None)
        }
    }
}

impl Drop for TerminalBackend {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        let _ = self.sender.send(PtyCmd::Shutdown);
    }
}

fn write_all_nonblocking(mut file: &std::fs::File, mut data: &[u8]) {
    let fd = file.as_raw_fd();
    while !data.is_empty() {
        match file.write(data) {
            Ok(0) => break,
            Ok(n) => data = &data[n..],
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                let mut pfd = libc::pollfd {
                    fd,
                    events: libc::POLLOUT,
                    revents: 0,
                };
                let ready = unsafe { libc::poll(&mut pfd, 1, 200) };
                if ready <= 0 {
                    break;
                }
            }
            Err(e) if e.kind() == ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
}
