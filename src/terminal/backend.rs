use std::borrow::Cow;
use std::collections::HashMap;
use std::env;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::event_loop::{EventLoop, EventLoopSender, Msg};
use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::sync::FairMutex;
use alacritty_terminal::term::Config as TermConfig;
use alacritty_terminal::term::Term;
use alacritty_terminal::tty;
use alacritty_terminal::vte::ansi::Rgb;
use crossbeam_channel::Sender;
use parking_lot::Mutex;

use crate::model::{TerminalId, TerminalStatus};
use crate::terminal::platform;

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Clone, Copy, Debug)]
pub struct SimpleTermSize {
    pub columns: usize,
    pub screen_lines: usize,
}

impl Dimensions for SimpleTermSize {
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
    pub pty_sender: Mutex<Option<EventLoopSender>>,
    pub ui_wakeup_tx: Sender<TerminalId>,
    pub bg_rgb: (u8, u8, u8),
    pub fg_rgb: (u8, u8, u8),
}

#[derive(Clone)]
pub struct OneEventListener {
    shared: Arc<SharedTerminalState>,
}

impl OneEventListener {
    fn notify_ui(&self) {
        self.shared.dirty.store(true, Ordering::Release);
        if !self.shared.wakeup_pending.swap(true, Ordering::AcqRel) {
            let _ = self.shared.ui_wakeup_tx.try_send(self.shared.id);
        }
    }
}

impl EventListener for OneEventListener {
    fn send_event(&self, event: Event) {
        match event {
            Event::Wakeup => {
                self.shared.last_output_ms.store(now_ms(), Ordering::Relaxed);
                self.notify_ui();
            }
            Event::Title(title) => {
                *self.shared.title.lock() = Some(title);
                self.notify_ui();
            }
            Event::ResetTitle => {
                *self.shared.title.lock() = None;
                self.notify_ui();
            }
            Event::Bell => {
                self.shared.attention.store(true, Ordering::Relaxed);
                self.notify_ui();
            }
            Event::PtyWrite(text) => {
                if let Some(sender) = self.shared.pty_sender.lock().as_ref() {
                    let _ = sender.send(Msg::Input(Cow::Owned(text.into_bytes())));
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
                    let _ = sender.send(Msg::Input(Cow::Owned(response.into_bytes())));
                }
            }
            Event::ClipboardStore(_, text) => {
                *self.shared.pending_clipboard.lock() = Some(text);
                self.notify_ui();
            }
            Event::Exit | Event::ChildExit(_) => {
                self.shared.exited.store(true, Ordering::Relaxed);
                self.notify_ui();
            }
            _ => {}
        }
    }
}

pub struct TerminalBackend {
    pub term: Arc<FairMutex<Term<OneEventListener>>>,
    pub shared: Arc<SharedTerminalState>,
    sender: EventLoopSender,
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
        let term = Arc::new(FairMutex::new(Term::new(term_config, &size, listener.clone())));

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

        let pty = tty::new(&pty_options, window_size, 0)?;
        #[cfg(not(windows))]
        let shell_pid = pty.child().id();
        #[cfg(windows)]
        let shell_pid = 0;

        let event_loop = EventLoop::new(term.clone(), listener, pty, true, false)?;
        let sender = event_loop.channel();
        *shared.pty_sender.lock() = Some(sender.clone());

        let _handle = event_loop.spawn();

        Ok(Self {
            term,
            shared,
            sender,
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
        let _ = self.sender.send(Msg::Input(Cow::Owned(bytes)));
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
        let _ = self.sender.send(Msg::Resize(WindowSize {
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

    /// Inspect live status and optional active foreground process name.
    /// True when the PTY produced output within the last ~1.8s (AI CLIs stream / animate while working).
    pub fn is_recently_active(&self) -> bool {
        let last_ms = self.shared.last_output_ms.load(Ordering::Relaxed);
        last_ms > 0 && now_ms().saturating_sub(last_ms) < 1800
    }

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
        let _ = self.sender.send(Msg::Shutdown);
    }
}
