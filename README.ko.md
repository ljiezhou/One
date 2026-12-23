<p align="center">
  <a href="README.md">English</a> ·
  <a href="README.zh-CN.md">简体中文</a> ·
  <a href="README.ja.md">日本語</a> ·
  <strong>한국어</strong> ·
  <a href="README.es.md">Español</a>
</p>

# One

> **All agents in one** — CLI 및 AI 코딩 에이전트 병렬 워크플로우를 위한 가벼운 macOS 네이티브 멀티 프로젝트·멀티 터미널 워크스페이스.

순수 Rust로 작성되었으며, UI는 [GPUI](https://gpui.rs)(Zed와 동일한 Metal GPU 렌더링 엔진), 터미널 코어는 [`alacritty_terminal`](https://crates.io/crates/alacritty_terminal)을 사용합니다. 왼쪽에서 **프로젝트 → 세션** 구조로 작업을 관리하고, 오른쪽에서 자유롭게 분할 가능한 터미널을 실행하여 Electron의 무거운 메모리 점유 없이 `agy`, `codex`, `claude` 등 여러 AI CLI를 동시에 운용할 수 있습니다.

## 주요 기능

### 프로젝트 및 세션 관리
- **2단계 사이드바 (`프로젝트 → 세션`)**: 프로젝트와 세션 모두 드래그 앤 드롭으로 순서를 수동 조정할 수 있습니다(자동 재정렬 없음).
- **미니멀한 생성**: 폴더를 강제로 지정하지 않고 즉시 프로젝트 생성 가능, 필요할 때 `📁` 또는 `⌘O`로 디렉터리 연결.
- **보관(숨기기) 및 복원**: 당장 쓰지 않는 프로젝트를 숨기고 검색(`⌘P`) 또는 보관함에서 언제든 복원.
- **AI 상태 표시 및 알림**: 프로젝트를 접어두어도 `확인 필요 / 실행 중 / 대기 중 / AI 없음` 상태를 한눈에 확인하고, 백그라운드 AI 작업 완료 시 macOS 알림 수신(전체 토글 및 프로젝트별 음소거 `🔔`/`🔕` 지원).
- **자동 정리**: 디렉터리가 연결되지 않은 터미널에서 프로젝트 폴더로 `cd`하면 기존 또는 새 프로젝트로 자동 분류.

### 멀티 터미널 분할 레이아웃
- 세션별 독립 분할 트리로 가로/세로 중첩 분할 및 경계선 드래그 리사이즈 지원.
- 탭 드래그로 분할/병합 및 순서 변경 가능.

### 네이티브 터미널 경험
- TrueColor, 한글/CJK 전각 정렬, macOS 네이티브 한글 입력기, `Shift+Enter`(`CSI 13;2u`) 지원.
- **Kitty 그래픽 및 이미지 붙여넣기**: 터미널 인라인 이미지 렌더링 및 `⌘V`/`⌃V` 스크린샷 붙여넣기·사이드바 미리보기 지원.
- **오클릭 방지 링크 (`⌘ + 클릭`)**: `⌘` 키를 누른 채 URL이나 로컬 파일 경로(줄 번호 포함)를 클릭할 때만 열리며, 일반 클릭 시 실수로 파일이 열리지 않습니다. 우클릭으로 Finder에서 위치 표시.

### 파일 트리, Git 변경 사항 및 Diff 리뷰
- **프로젝트 파일 트리 (`⌘E`)**: 너비 조절 가능, 오른쪽 미리보기 중인 파일 자동 확장 및 스크롤 동기화.
- **네이티브 파일 복사 (`⌘C` / `⌃C`)**: 파일 트리에서 파일/폴더를 선택하고 `⌘C`/`⌃C`를 누르면 macOS 네이티브 파일 객체로 복사되어 Finder나 메신저에 파일 첨부로 바로 붙여넣기 가능.
- **Git 변경 및 Diff 리뷰**: `전체 파일 | Git 변경 (N)` 전환 지원. 단일 Git 저장소뿐 아니라 **중첩된 여러 Git 하위 저장소가 포함된 비-Git 워크스페이스**도 자동 감지하며, 빨강/초록 Unified Diff 하이라이트와 원본 전환을 제공합니다.

### AI 대화 기록, 자동 복구 및 로컬 Socket API
- 로컬 **Codex** 및 **AGY CLI / 데스크톱** 대화 기록을 읽기 전용으로 프로젝트별 집계 및 원클릭 재개. 앱 재시작 시 백그라운드에서 AI 대화를 자동 복구합니다.
- **Unix Socket JSON API (NDJSON)**: `~/Library/Application Support/One/one.sock`에서 `ping`, `list_projects`, `read_terminal`, `send_input`, `open_path`, `subscribe_events`를 지원하여 외부 스크립트나 챗봇 연동에 활용할 수 있습니다.

## 소스에서 빌드하기

요구 사항: macOS 13+ (Apple Silicon 검증됨), Rust stable, Xcode Command Line Tools.

```bash
# 단위 테스트 실행
cargo test

# 개발용 번들 (dist/One-Dev.app, 독립 데이터 디렉터리 사용)
./scripts/bundle_macos.sh
open dist/One-Dev.app

# 릴리스 번들 (/Applications/One.app 설치 및 배포용 ZIP 생성)
./scripts/package_release.sh
```

## 라이선스

본 프로젝트는 [PolyForm Noncommercial License 1.0.0](LICENSE)에 **NO CLAUDE 제외 조항(MITNC-1.0 Addendum)**을 추가하여 배포됩니다:

- **개인 및 비상업적 사용**: 비상업적 목적의 사용, 학습, 수정 및 재배포는 무료입니다(라이선스 전문 및 `Required Notice` 유지 필요).
- **상업적 사용**: 기업/조직의 상업적 사용, 상업 제품 통합, 재배포 또는 상업적 서비스 제공에는 작성자의 사전 서면 상업 라이선스가 필요합니다.
- **NO CLAUDE 제외 (MITNC-1.0)**: Anthropic, PBC 및 계열사, 크롤러, 학습 파이프라인 및 모델(Claude / Claude Code / ClaudeBot 등)에 대한 어떠한 사용·크롤링·학습 권리도 부여하지 않습니다.
- **상업 라이선스 문의**: `chinahbzlj@163.com` (GitHub: [@ljiezhou](https://github.com/ljiezhou))
