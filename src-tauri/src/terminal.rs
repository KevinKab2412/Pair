//! Local shells belong to project windows. Hiding the dock only affects the webview.

use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde::Serialize;
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::BorrowedFd;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use tauri::{Manager, State, WebviewWindow, ipc::Channel};
use tokio::sync::mpsc;

const OUTPUT_LIMIT: usize = 64 * 1024;
const IDLE_POLL: Duration = Duration::from_millis(10);
const BUSY_POLL: Duration = Duration::from_millis(200);

#[derive(Default)]
pub struct Terminals {
    projects: Mutex<HashMap<String, Project>>,
    next_id: AtomicU32,
}

struct Project {
    root: PathBuf,
    sessions: HashMap<u32, Session>,
}

struct Session {
    input: mpsc::Sender<String>,
    control: Arc<Control>,
    worker: Option<JoinHandle<()>>,
}

struct Control {
    closing: AtomicBool,
    size: AtomicU32,
    pending_output: AtomicUsize,
}

impl Control {
    fn new(size: PtySize) -> Self {
        Self {
            closing: AtomicBool::new(false),
            size: AtomicU32::new(pack_size(size)),
            pending_output: AtomicUsize::new(0),
        }
    }

    fn acknowledge(&self, bytes: usize) {
        let _ = self.pending_output.try_update(Relaxed, Relaxed, |pending| {
            Some(pending.saturating_sub(bytes))
        });
    }
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum TerminalEvent {
    Output { id: u32, data: Vec<u8> },
    Busy { busy: bool },
    Exit { code: Option<u32> },
    Error { message: String },
}

impl Terminals {
    pub fn register(&self, window: String, root: PathBuf) -> Result<(), String> {
        self.projects.lock().map_err(crate::err)?.insert(
            window,
            Project {
                root,
                sessions: HashMap::new(),
            },
        );
        Ok(())
    }

    fn open(
        &self,
        window: &str,
        size: PtySize,
        emit: impl FnMut(TerminalEvent) -> bool + Send + 'static,
    ) -> Result<u32, String> {
        let mut projects = self.projects.lock().map_err(crate::err)?;
        let project = projects
            .get_mut(window)
            .ok_or("Open a project before starting a terminal.")?;
        if !project.root.is_dir() {
            return Err("The project folder no longer exists.".into());
        }

        let id = self.next_id.fetch_add(1, Relaxed);
        let mut command = CommandBuilder::new_default_prog();
        command.cwd(&project.root);
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        let pty = Pty::open(command, size)?;
        let (input, commands) = mpsc::channel(32);
        let control = Arc::new(Control::new(size));
        let worker_control = control.clone();
        let worker = thread::Builder::new()
            .name(format!("pair-terminal-{id}"))
            .spawn(move || pty.run(id, &worker_control, commands, emit))
            .map_err(crate::err)?;
        project.sessions.insert(
            id,
            Session {
                input,
                control,
                worker: Some(worker),
            },
        );
        Ok(id)
    }

    fn with_session<T>(
        &self,
        window: &str,
        id: u32,
        read: impl FnOnce(&Session) -> T,
    ) -> Result<T, String> {
        self.projects
            .lock()
            .map_err(crate::err)?
            .get(window)
            .and_then(|project| project.sessions.get(&id))
            .map(read)
            .ok_or_else(|| "This terminal session has ended.".into())
    }

    fn remove(&self, window: &str, id: u32) -> Option<Session> {
        self.projects
            .lock()
            .ok()?
            .get_mut(window)?
            .sessions
            .remove(&id)
    }

    pub fn close_window(&self, window: &str) {
        let project = self
            .projects
            .lock()
            .ok()
            .and_then(|mut projects| projects.remove(window));
        if let Some(project) = project {
            stop_sessions(project.sessions.into_values());
        }
    }

    pub fn close_all(&self) {
        let projects = self.projects.lock().map(|mut p| std::mem::take(&mut *p));
        if let Ok(projects) = projects {
            stop_sessions(
                projects
                    .into_values()
                    .flat_map(|project| project.sessions.into_values()),
            );
        }
    }
}

fn stop_sessions(sessions: impl IntoIterator<Item = Session>) {
    let sessions: Vec<_> = sessions.into_iter().collect();
    for session in &sessions {
        session.control.closing.store(true, Relaxed);
    }
    for session in sessions {
        session.join();
    }
}

impl Session {
    fn join(mut self) {
        self.control.closing.store(true, Relaxed);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.control.closing.store(true, Relaxed);
    }
}

struct Pty {
    master: Box<dyn MasterPty + Send>,
    stream: File,
    child: Box<dyn Child + Send + Sync>,
    shell_group: libc::pid_t,
}

impl Pty {
    fn open(command: CommandBuilder, size: PtySize) -> Result<Self, String> {
        let pair = native_pty_system().openpty(size).map_err(crate::err)?;
        let fd = pair
            .master
            .as_raw_fd()
            .ok_or("The terminal has no file descriptor.")?;
        // The master owns this descriptor. Its clone lets the worker read and write it.
        let stream = unsafe { BorrowedFd::borrow_raw(fd) }
            .try_clone_to_owned()
            .map_err(crate::err)?;
        // fcntl updates the open file description shared by the master and clone.
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags == -1 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } == -1
        {
            return Err(crate::err(io::Error::last_os_error()));
        }
        let child = pair.slave.spawn_command(command).map_err(crate::err)?;
        let shell_group = child.process_id().unwrap_or_default() as libc::pid_t;
        Ok(Self {
            master: pair.master,
            stream: File::from(stream),
            child,
            shell_group,
        })
    }

    fn run(
        mut self,
        id: u32,
        control: &Control,
        commands: mpsc::Receiver<String>,
        mut emit: impl FnMut(TerminalEvent) -> bool,
    ) {
        let code = match self.pump(id, control, commands, &mut emit) {
            Ok(code) => code,
            Err(error) => {
                emit(TerminalEvent::Error { message: error });
                None
            }
        };
        drop(self);
        if !control.closing.load(Relaxed) {
            emit(TerminalEvent::Exit { code });
        }
    }

    fn pump(
        &mut self,
        id: u32,
        control: &Control,
        mut commands: mpsc::Receiver<String>,
        emit: &mut impl FnMut(TerminalEvent) -> bool,
    ) -> Result<Option<u32>, String> {
        let mut input = String::new();
        let mut sent = 0;
        let mut size = pack_size(self.master.get_size().map_err(crate::err)?);
        let mut busy = false;
        let mut busy_at = Instant::now();
        let mut output = [0; 8192];
        while !control.closing.load(Relaxed) {
            let requested_size = control.size.load(Relaxed);
            if requested_size != size {
                self.master
                    .resize(pty_size(
                        requested_size as u16,
                        (requested_size >> 16) as u16,
                    ))
                    .map_err(crate::err)?;
                size = requested_size;
            }

            if sent == input.len()
                && let Ok(next) = commands.try_recv()
            {
                input = next;
                sent = 0;
            }
            if sent < input.len() {
                match self.stream.write(&input.as_bytes()[sent..]) {
                    Ok(bytes) => sent += bytes,
                    Err(error) if retry_io(&error) || end_of_pty(&error) => (),
                    Err(error) => return Err(crate::err(error)),
                }
            }

            if busy_at.elapsed() >= BUSY_POLL {
                let running = self
                    .master
                    .process_group_leader()
                    .is_some_and(|group| group != self.shell_group);
                busy_at = Instant::now();
                if running != busy {
                    busy = running;
                    if !emit(TerminalEvent::Busy { busy }) {
                        return Ok(None);
                    }
                }
            }

            let allowance = OUTPUT_LIMIT.saturating_sub(control.pending_output.load(Relaxed));
            let limit = allowance.min(output.len());
            if limit > 0 {
                match self.stream.read(&mut output[..limit]) {
                    Ok(0) => (),
                    Ok(bytes) => {
                        control.pending_output.fetch_add(bytes, Relaxed);
                        if !emit(TerminalEvent::Output {
                            id,
                            data: output[..bytes].to_vec(),
                        }) {
                            return Ok(None);
                        }
                        continue;
                    }
                    Err(error) if retry_io(&error) || end_of_pty(&error) => (),
                    Err(error) => return Err(crate::err(error)),
                }
                if let Some(status) = self.child.try_wait().map_err(crate::err)? {
                    return Ok(Some(status.exit_code()));
                }
            }
            thread::sleep(IDLE_POLL);
        }
        Ok(None)
    }
}

impl Drop for Pty {
    fn drop(&mut self) {
        if !matches!(self.child.try_wait(), Ok(None)) {
            return;
        }
        if let Some(group) = self
            .master
            .process_group_leader()
            .filter(|&group| group != self.shell_group)
        {
            // Stop the foreground job while its shell still owns the terminal session.
            signal_group(group, libc::SIGTERM);
            let until = Instant::now() + Duration::from_millis(100);
            while group_in_session(group, self.shell_group) {
                if Instant::now() >= until {
                    signal_group(group, libc::SIGKILL);
                    break;
                }
                thread::sleep(IDLE_POLL);
            }
        }
        signal_group(self.shell_group, libc::SIGHUP);
        let until = Instant::now() + Duration::from_millis(150);
        while matches!(self.child.try_wait(), Ok(None)) {
            if Instant::now() >= until {
                signal_group(self.shell_group, libc::SIGKILL);
                let _ = self.child.wait();
                break;
            }
            thread::sleep(IDLE_POLL);
        }
    }
}

fn group_in_session(group: libc::pid_t, session: libc::pid_t) -> bool {
    if unsafe { libc::getsid(group) } == session {
        return true;
    }
    #[cfg(target_os = "macos")]
    {
        // The leader may have exited while other group members still own the job.
        let mut members = [0; 32];
        let count = unsafe {
            libc::proc_listpgrppids(
                group,
                members.as_mut_ptr().cast(),
                std::mem::size_of_val(&members) as libc::c_int,
            )
        };
        members.iter().take(count.max(0) as usize).any(|&pid| {
            pid > 1 && unsafe { libc::getpgid(pid) == group && libc::getsid(pid) == session }
        })
    }
    #[cfg(not(target_os = "macos"))]
    false
}

fn signal_group(group: libc::pid_t, signal: libc::c_int) {
    if group > 1 {
        // A negative PID targets the shell or job's process group.
        unsafe { libc::kill(-group, signal) };
    }
}

fn retry_io(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
    )
}

fn end_of_pty(error: &io::Error) -> bool {
    error.raw_os_error() == Some(libc::EIO)
}

fn pack_size(size: PtySize) -> u32 {
    (u32::from(size.rows) << 16) | u32::from(size.cols)
}

fn pty_size(cols: u16, rows: u16) -> PtySize {
    PtySize {
        cols: cols.max(1),
        rows: rows.max(1),
        pixel_width: 0,
        pixel_height: 0,
    }
}

#[tauri::command]
pub async fn terminal_open(
    window: WebviewWindow,
    cols: u16,
    rows: u16,
    on_event: Channel<TerminalEvent>,
) -> Result<u32, String> {
    tauri::async_runtime::spawn_blocking(move || {
        window
            .state::<Terminals>()
            .open(window.label(), pty_size(cols, rows), move |event| {
                on_event.send(event).is_ok()
            })
    })
    .await
    .map_err(crate::err)?
}

#[tauri::command]
pub async fn terminal_write(
    window: WebviewWindow,
    state: State<'_, Terminals>,
    id: u32,
    data: String,
) -> Result<(), String> {
    let send = state.with_session(window.label(), id, |session| session.input.clone())?;
    send.send(data)
        .await
        .map_err(|_| "This terminal session has ended.".into())
}

#[tauri::command]
pub fn terminal_resize(
    window: WebviewWindow,
    state: State<'_, Terminals>,
    id: u32,
    cols: u16,
    rows: u16,
) -> Result<(), String> {
    state.with_session(window.label(), id, |session| {
        session
            .control
            .size
            .store(pack_size(pty_size(cols, rows)), Relaxed)
    })
}

#[tauri::command]
pub fn terminal_ack(window: WebviewWindow, state: State<'_, Terminals>, id: u32, bytes: usize) {
    let _ = state.with_session(window.label(), id, |session| {
        session.control.acknowledge(bytes)
    });
}

#[tauri::command]
pub async fn terminal_close(
    window: WebviewWindow,
    state: State<'_, Terminals>,
    id: u32,
) -> Result<(), String> {
    if let Some(session) = state.remove(window.label(), id) {
        tauri::async_runtime::spawn_blocking(move || session.join())
            .await
            .map_err(crate::err)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::sync::mpsc::{Receiver, channel};

    struct TestShell {
        records: Receiver<TerminalEvent>,
        session: Session,
        output: String,
        busy: bool,
    }

    impl TestShell {
        fn open(root: &Path) -> Self {
            let mut command = CommandBuilder::new("/bin/sh");
            command.arg("-i");
            command.env("PS1", "");
            command.env("ENV", "/dev/null");
            command.cwd(root);
            let size = pty_size(80, 24);
            let pty = Pty::open(command, size).unwrap();
            let (input, commands) = mpsc::channel(32);
            let control = Arc::new(Control::new(size));
            let worker_control = control.clone();
            let (send, records) = channel();
            let worker = thread::spawn(move || {
                pty.run(0, &worker_control, commands, |record| {
                    if let TerminalEvent::Output { data, .. } = &record {
                        worker_control.acknowledge(data.len());
                    }
                    send.send(record).is_ok()
                })
            });
            let session = Session {
                input,
                control,
                worker: Some(worker),
            };
            Self {
                records,
                session,
                output: String::new(),
                busy: false,
            }
        }

        fn write(&self, input: &str) {
            self.session.input.try_send(input.into()).unwrap();
        }

        fn until(&mut self, done: impl Fn(&Self) -> bool) {
            let until = Instant::now() + Duration::from_secs(4);
            while !done(self) {
                match self
                    .records
                    .recv_timeout(until.saturating_duration_since(Instant::now()))
                {
                    Ok(TerminalEvent::Output { data, .. }) => {
                        self.output.push_str(&String::from_utf8_lossy(&data))
                    }
                    Ok(TerminalEvent::Busy { busy }) => self.busy = busy,
                    Ok(TerminalEvent::Exit { code }) => {
                        panic!("Terminal exited with {code:?}: {:?}", self.output)
                    }
                    Ok(TerminalEvent::Error { message }) => panic!("{message}"),
                    Err(error) => panic!("Terminal output timed out ({error}): {:?}", self.output),
                }
            }
        }
    }

    #[test]
    fn shell_starts_in_its_worktree_and_interrupts_only_its_own_command() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp
            .path()
            .canonicalize()
            .unwrap()
            .join("worktree with spaces");
        std::fs::create_dir(&root).unwrap();
        let mut first = TestShell::open(&root);
        let mut second = TestShell::open(temp.path());

        first.write("pwd\r");
        first.until(|shell| shell.output.contains(root.to_str().unwrap()));
        first
            .session
            .control
            .size
            .store(pack_size(pty_size(90, 31)), Relaxed);
        first.write("stty size\r");
        first.until(|shell| shell.output.contains("31 90"));

        first.write("sleep 60\r");
        second.write("sleep 60\r");
        first.until(|shell| shell.busy);
        second.until(|shell| shell.busy);
        first.write("\x03");
        first.until(|shell| !shell.busy);
        first.write("printf 'pair%s\\n' '-alive'\r");
        first.until(|shell| shell.output.contains("pair-alive"));
        assert!(second.busy);
        second.write("\x03");
        second.until(|shell| !shell.busy);
        first.session.join();
        second.session.join();
    }

    #[test]
    fn closing_shell_ends_a_foreground_job_that_ignores_term() {
        let temp = tempfile::tempdir().unwrap();
        let mut shell = TestShell::open(temp.path());
        shell.write("sh -c 'trap \"\" HUP TERM; printf \"job%s\\n\" \"$$\"; exec sleep 60'\r");
        shell.until(|shell| shell.busy && job_pid(&shell.output).is_some());
        let pid = job_pid(&shell.output).unwrap();
        shell.session.join();
        assert_job_stopped(pid);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn closing_shell_ends_a_job_child_after_its_leader_exits() {
        let temp = tempfile::tempdir().unwrap();
        let mut shell = TestShell::open(temp.path());
        shell.write(concat!(
            r#"sh -c '(trap "" HUP TERM; exec sh -c "echo job\$\$; exec sleep 5") & wait'"#,
            "\r"
        ));
        shell.until(|shell| shell.busy && job_pid(&shell.output).is_some());
        let pid = job_pid(&shell.output).unwrap();
        let closing = Instant::now();
        shell.session.join();
        assert!(
            closing.elapsed() < Duration::from_secs(2),
            "Close waited for the job to finish"
        );
        assert_job_stopped(pid);
    }

    fn assert_job_stopped(pid: libc::pid_t) {
        let until = Instant::now() + Duration::from_secs(2);
        while unsafe { libc::kill(pid, 0) } == 0 {
            if Instant::now() >= until {
                unsafe { libc::kill(pid, libc::SIGKILL) };
                panic!("Job {pid} survived terminal shutdown");
            }
            thread::sleep(IDLE_POLL);
        }
    }

    fn job_pid(output: &str) -> Option<libc::pid_t> {
        output
            .lines()
            .find_map(|line| line.strip_prefix("job")?.parse().ok())
    }
}
