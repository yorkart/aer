use std::io;
use std::io::IsTerminal;
use std::io::Read;
use std::time::Duration;

use anyhow::Context;
use anyhow::Result;
use codex_utils_pty::ProcessHandle;
use codex_utils_pty::TerminalSize;
use codex_utils_pty::spawn_pty_process;
use tokio::io::AsyncWriteExt;

use crate::exec::LaunchPlan;

const PTY_STDIN_EOF_CLOSE_DELAY: Duration = Duration::from_millis(50);

pub(crate) fn spawn_pty(launch: LaunchPlan) -> Result<u8> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_io()
        .enable_time()
        .build()
        .context("failed to create PTY runtime")?;

    runtime.block_on(spawn_pty_async(launch))
}

async fn spawn_pty_async(launch: LaunchPlan) -> Result<u8> {
    let _terminal_mode = TerminalModeGuard::enter_if_tty()?;
    let size = current_terminal_size();
    let spawned = spawn_pty_process(
        &launch.program,
        &launch.args,
        launch.cwd.as_path(),
        &launch.env,
        &launch.arg0,
        size,
    )
    .await
    .with_context(|| format!("failed to spawn PTY command {}", launch.program))?;

    let session = spawned.session;
    let mut stdin_eof_rx = spawn_stdin_forwarder(&session)?;
    let mut stdout_rx = spawned.stdout_rx;
    let mut stderr_rx = spawned.stderr_rx;
    let mut stdout_open = true;
    let mut stderr_open = true;
    let exit_rx = spawned.exit_rx;
    tokio::pin!(exit_rx);
    let mut stdin_close_pending = false;
    let stdin_close_delay = tokio::time::sleep(Duration::MAX);
    tokio::pin!(stdin_close_delay);

    let exit_code = loop {
        tokio::select! {
            eof = async {
                match stdin_eof_rx.as_mut() {
                    Some(receiver) => receiver.await.ok(),
                    None => None,
                }
            }, if stdin_eof_rx.is_some() => {
                stdin_eof_rx = None;
                if eof.is_some() {
                    stdin_close_pending = true;
                    stdin_close_delay.as_mut().reset(tokio::time::Instant::now() + PTY_STDIN_EOF_CLOSE_DELAY);
                }
            }
            _ = &mut stdin_close_delay, if stdin_close_pending => {
                session.close_stdin();
                stdin_close_pending = false;
            }
            chunk = stdout_rx.recv(), if stdout_open => {
                match chunk {
                    Some(chunk) => write_stdout_chunk(&chunk).await?,
                    None => stdout_open = false,
                }
            }
            chunk = stderr_rx.recv(), if stderr_open => {
                match chunk {
                    Some(chunk) => write_stderr_chunk(&chunk).await?,
                    None => stderr_open = false,
                }
            }
            result = &mut exit_rx => break result.unwrap_or(1),
        }
    };

    session.close_stdin();
    drain_pty_output(
        &mut stdout_rx,
        &mut stderr_rx,
        &mut stdout_open,
        &mut stderr_open,
    )
    .await?;

    Ok(exit_code_to_u8(exit_code))
}

fn spawn_stdin_forwarder(
    session: &ProcessHandle,
) -> Result<Option<tokio::sync::oneshot::Receiver<()>>> {
    let writer = session.writer_sender();
    let (stdin_eof_tx, stdin_eof_rx) = if io::stdin().is_terminal() {
        (None, None)
    } else {
        let (sender, receiver) = tokio::sync::oneshot::channel();
        (Some(sender), Some(receiver))
    };

    std::thread::Builder::new()
        .name("aer-pty-stdin".to_string())
        .spawn(move || {
            let mut stdin = io::stdin().lock();
            let mut buffer = [0_u8; 8192];

            loop {
                match stdin.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(bytes_read) => {
                        if writer.blocking_send(buffer[..bytes_read].to_vec()).is_err() {
                            break;
                        }
                    }
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(_) => break,
                }
            }

            if let Some(sender) = stdin_eof_tx {
                let _ = sender.send(());
            }
        })
        .context("failed to spawn PTY stdin forwarder")?;

    Ok(stdin_eof_rx)
}

async fn drain_pty_output(
    stdout_rx: &mut tokio::sync::mpsc::Receiver<Vec<u8>>,
    stderr_rx: &mut tokio::sync::mpsc::Receiver<Vec<u8>>,
    stdout_open: &mut bool,
    stderr_open: &mut bool,
) -> Result<()> {
    let quiet = if cfg!(windows) {
        Duration::from_millis(200)
    } else {
        Duration::from_millis(50)
    };
    let max = if cfg!(windows) {
        Duration::from_millis(2_000)
    } else {
        Duration::from_millis(500)
    };
    let deadline = tokio::time::Instant::now() + max;

    while tokio::time::Instant::now() < deadline && (*stdout_open || *stderr_open) {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        let wait = std::cmp::min(quiet, remaining);
        match tokio::time::timeout(
            wait,
            forward_one_pty_output(stdout_rx, stderr_rx, stdout_open, stderr_open),
        )
        .await
        {
            Ok(Ok(true)) => continue,
            Ok(Ok(false)) | Err(_) => break,
            Ok(Err(error)) => return Err(error).context("failed to drain PTY output"),
        }
    }

    Ok(())
}

async fn forward_one_pty_output(
    stdout_rx: &mut tokio::sync::mpsc::Receiver<Vec<u8>>,
    stderr_rx: &mut tokio::sync::mpsc::Receiver<Vec<u8>>,
    stdout_open: &mut bool,
    stderr_open: &mut bool,
) -> io::Result<bool> {
    loop {
        if !*stdout_open && !*stderr_open {
            return Ok(false);
        }

        tokio::select! {
            chunk = stdout_rx.recv(), if *stdout_open => {
                match chunk {
                    Some(chunk) => {
                        write_stdout_chunk(&chunk).await?;
                        return Ok(true);
                    }
                    None => *stdout_open = false,
                }
            }
            chunk = stderr_rx.recv(), if *stderr_open => {
                match chunk {
                    Some(chunk) => {
                        write_stderr_chunk(&chunk).await?;
                        return Ok(true);
                    }
                    None => *stderr_open = false,
                }
            }
        }
    }
}

async fn write_stdout_chunk(chunk: &[u8]) -> io::Result<()> {
    let mut stdout = tokio::io::stdout();
    stdout.write_all(chunk).await?;
    stdout.flush().await
}

async fn write_stderr_chunk(chunk: &[u8]) -> io::Result<()> {
    let mut stderr = tokio::io::stderr();
    stderr.write_all(chunk).await?;
    stderr.flush().await
}

fn current_terminal_size() -> TerminalSize {
    #[cfg(unix)]
    if let Some(size) = current_terminal_size_from_ioctl() {
        return size;
    }

    let rows = read_terminal_size_env("LINES").unwrap_or(TerminalSize::default().rows);
    let cols = read_terminal_size_env("COLUMNS").unwrap_or(TerminalSize::default().cols);
    TerminalSize { rows, cols }
}

fn read_terminal_size_env(name: &str) -> Option<u16> {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse::<u16>().ok())
        .filter(|value| *value > 0)
}

#[cfg(unix)]
fn current_terminal_size_from_ioctl() -> Option<TerminalSize> {
    let mut winsize = std::mem::MaybeUninit::<libc::winsize>::uninit();
    let result =
        unsafe { libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, winsize.as_mut_ptr()) };
    if result != 0 {
        return None;
    }

    let winsize = unsafe { winsize.assume_init() };
    if winsize.ws_row == 0 || winsize.ws_col == 0 {
        return None;
    }

    Some(TerminalSize {
        rows: winsize.ws_row,
        cols: winsize.ws_col,
    })
}

struct TerminalModeGuard {
    #[cfg(unix)]
    original: Option<libc::termios>,
}

impl TerminalModeGuard {
    fn enter_if_tty() -> Result<Self> {
        #[cfg(unix)]
        {
            if unsafe { libc::isatty(libc::STDIN_FILENO) } != 1 {
                return Ok(Self { original: None });
            }

            let mut original = std::mem::MaybeUninit::<libc::termios>::uninit();
            if unsafe { libc::tcgetattr(libc::STDIN_FILENO, original.as_mut_ptr()) } != 0 {
                return Err(io::Error::last_os_error()).context("failed to read terminal mode");
            }
            let original = unsafe { original.assume_init() };
            let mut raw = original;
            raw.c_iflag &= !(libc::BRKINT | libc::ICRNL | libc::INPCK | libc::ISTRIP | libc::IXON);
            raw.c_oflag &= !libc::OPOST;
            raw.c_cflag |= libc::CS8;
            raw.c_lflag &= !(libc::ECHO | libc::ICANON | libc::IEXTEN | libc::ISIG);
            raw.c_cc[libc::VMIN] = 1;
            raw.c_cc[libc::VTIME] = 0;

            if unsafe { libc::tcsetattr(libc::STDIN_FILENO, libc::TCSAFLUSH, &raw) } != 0 {
                return Err(io::Error::last_os_error())
                    .context("failed to enable raw terminal mode");
            }

            Ok(Self {
                original: Some(original),
            })
        }

        #[cfg(not(unix))]
        {
            Ok(Self {})
        }
    }
}

impl Drop for TerminalModeGuard {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(original) = &self.original {
            unsafe {
                libc::tcsetattr(libc::STDIN_FILENO, libc::TCSAFLUSH, original);
            }
        }
    }
}

fn exit_code_to_u8(code: i32) -> u8 {
    u8::try_from(code).unwrap_or(1)
}
