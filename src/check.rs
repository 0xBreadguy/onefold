use std::collections::{HashSet, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::render::sha256_hex;

pub const EXIT_TIMEOUT: i32 = 124;
pub const EXIT_RUNNER_ERROR: i32 = 125;
pub const EXIT_NOT_EXECUTABLE: i32 = 126;
pub const EXIT_NOT_FOUND: i32 = 127;

const MAX_DIAG_LINES: usize = 15;
const MAX_RETAINED_LOGS: usize = 20;
const MAX_LOG_AGE_SECS: u64 = 7 * 24 * 60 * 60;

#[derive(Debug, Clone)]
pub struct CheckOptions {
    pub head_lines: usize,
    pub tail_lines: usize,
    pub pass_tail_lines: usize,
    pub max_bytes: usize,
    pub timeout_secs: Option<f64>,
    pub keep_log: bool,
    pub label: Option<String>,
    pub cwd: Option<PathBuf>,
}

impl Default for CheckOptions {
    fn default() -> Self {
        Self {
            head_lines: 15,
            tail_lines: 30,
            pass_tail_lines: 8,
            max_bytes: 6 * 1024,
            timeout_secs: None,
            keep_log: false,
            label: None,
            cwd: None,
        }
    }
}

pub fn run_check(cmd: &[String], opts: &CheckOptions) -> i32 {
    if cmd.is_empty() {
        eprintln!("kith check: missing command after `--`");
        return EXIT_RUNNER_ERROR;
    }

    let run_cwd = opts
        .cwd
        .clone()
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."));
    let label = opts
        .label
        .as_deref()
        .map(|s| slug(s, 40))
        .unwrap_or_else(|| default_label(cmd));

    let log_dir = resolve_log_dir(&run_cwd);
    let (mut log_file, mut log_path) = match &log_dir {
        Some(dir) => match open_log_file(dir, &label) {
            Some((f, p)) => (Some(f), Some(p)),
            None => (None, None),
        },
        None => (None, None),
    };

    if log_file.is_none() {
        eprintln!("kith check: scratch log unavailable; using bounded in-memory buffer");
    }

    let initial_log_str = log_path
        .as_ref()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "unavailable".into());
    println!("kith check: running {label} (log={initial_log_str})");
    let _ = std::io::stdout().flush();

    let start = Instant::now();

    let mut command = Command::new(&cmd[0]);
    command
        .args(&cmd[1..])
        .current_dir(&run_cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        // Put the child in its own session & process group so timeouts terminate
        // the entire process tree cleanly.
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }

    let mut child = match command.spawn() {
        Ok(c) => c,
        Err(err) => {
            let code = match err.kind() {
                std::io::ErrorKind::NotFound => {
                    eprintln!("kith check: command not found: {} ({err})", cmd[0]);
                    EXIT_NOT_FOUND
                }
                std::io::ErrorKind::PermissionDenied => {
                    eprintln!("kith check: cannot execute {}: {err}", cmd[0]);
                    EXIT_NOT_EXECUTABLE
                }
                _ => {
                    eprintln!("kith check: failed to spawn {}: {err}", cmd[0]);
                    EXIT_RUNNER_ERROR
                }
            };
            drop(log_file);
            if !opts.keep_log
                && let Some(ref p) = log_path
            {
                let _ = fs::remove_file(p);
                log_path = None;
            }
            let summary = format_summary(
                &label,
                code,
                start.elapsed().as_secs_f64(),
                0,
                &[],
                &[],
                &[],
                log_display(&log_path, opts.keep_log, &initial_log_str),
                opts.max_bytes,
                opts.pass_tail_lines,
            );
            print!("{summary}");
            let _ = std::io::stdout().flush();
            return code;
        }
    };

    #[cfg(windows)]
    let win_job = windows_job::JobGuard::attach(&child);

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let (tx, rx) = mpsc::channel::<Vec<u8>>();

    let stdout_handle = stdout.map(|out| {
        let tx = tx.clone();
        thread::spawn(move || pump_lines(out, tx))
    });
    let stderr_handle = stderr.map(|err| {
        let tx = tx.clone();
        thread::spawn(move || pump_lines(err, tx))
    });
    drop(tx);

    let head_cap = opts.head_lines;
    let tail_cap = opts.tail_lines.max(opts.pass_tail_lines).max(1);

    let aggregator = thread::spawn(move || {
        let mut head_lines: Vec<(usize, String)> = Vec::new();
        let mut tail_buf: VecDeque<(usize, String)> = VecDeque::with_capacity(tail_cap);
        let mut diag_lines: Vec<(usize, String)> = Vec::new();
        let mut diag_seen: HashSet<String> = HashSet::new();
        let mut total_lines = 0usize;

        while let Ok(raw) = rx.recv() {
            if let Some(ref mut f) = log_file {
                let _ = f.write_all(&raw);
            }
            total_lines += 1;
            let text = String::from_utf8_lossy(&raw);
            let cleaned = strip_ansi(&text).trim_end_matches(['\r', '\n']).to_string();
            let entry = (total_lines, cleaned.clone());

            if head_lines.len() < head_cap {
                head_lines.push(entry.clone());
            }
            if tail_buf.len() == tail_cap {
                tail_buf.pop_front();
            }
            tail_buf.push_back(entry.clone());

            if diag_lines.len() < MAX_DIAG_LINES
                && !cleaned.is_empty()
                && is_diagnostic_line(&cleaned)
                && diag_seen.insert(cleaned)
            {
                diag_lines.push(entry);
            }
        }
        if let Some(ref mut f) = log_file {
            let _ = f.flush();
        }
        (total_lines, head_lines, tail_buf, diag_lines)
    });

    let deadline = opts
        .timeout_secs
        .map(|s| Instant::now() + Duration::from_secs_f64(s.max(0.001)));

    let (status_opt, timed_out) = wait_with_timeout(
        &mut child,
        deadline,
        #[cfg(windows)]
        win_job.as_ref(),
    );

    if let Some(h) = stdout_handle {
        let _ = h.join();
    }
    if let Some(h) = stderr_handle {
        let _ = h.join();
    }
    let (total_lines, head_lines, tail_buf, diag_lines) = aggregator
        .join()
        .unwrap_or_else(|_| (0, Vec::new(), VecDeque::new(), Vec::new()));

    let exit_code = if timed_out {
        EXIT_TIMEOUT
    } else if let Some(status) = status_opt {
        exit_code_from_status(status)
    } else {
        EXIT_RUNNER_ERROR
    };

    if exit_code == 0
        && !opts.keep_log
        && let Some(ref p) = log_path
        && fs::remove_file(p).is_ok()
    {
        log_path = None;
    }

    if let Some(ref dir) = log_dir {
        let keep = if exit_code != 0 || opts.keep_log {
            log_path.as_deref()
        } else {
            None
        };
        prune_logs(dir, keep);
    }

    let tail_vec: Vec<(usize, String)> = tail_buf.into_iter().collect();
    let summary = format_summary(
        &label,
        exit_code,
        start.elapsed().as_secs_f64(),
        total_lines,
        &head_lines,
        &tail_vec,
        &diag_lines,
        log_display(&log_path, opts.keep_log, &initial_log_str),
        opts.max_bytes,
        opts.pass_tail_lines,
    );
    print!("{summary}");
    let _ = std::io::stdout().flush();

    exit_code
}

fn pump_lines<R: std::io::Read>(reader: R, tx: mpsc::Sender<Vec<u8>>) {
    let mut buf = BufReader::new(reader);
    loop {
        let mut line = Vec::new();
        match buf.read_until(b'\n', &mut line) {
            Ok(0) => break,
            Ok(_) => {
                if tx.send(line).is_err() {
                    break;
                }
            }
            Err(_) => break,
        }
    }
}

fn wait_with_timeout(
    child: &mut Child,
    deadline: Option<Instant>,
    #[cfg(windows)] win_job: Option<&windows_job::JobGuard>,
) -> (Option<std::process::ExitStatus>, bool) {
    let Some(dl) = deadline else {
        return (child.wait().ok(), false);
    };

    loop {
        match child.try_wait() {
            Ok(Some(status)) => return (Some(status), false),
            Ok(None) => {
                if Instant::now() >= dl {
                    terminate_process_tree(
                        child,
                        #[cfg(windows)]
                        win_job,
                    );
                    let _ = child.wait();
                    return (None, true);
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(_) => return (None, false),
        }
    }
}

#[cfg(unix)]
fn terminate_process_tree(child: &mut Child) {
    let pgid = child.id() as libc::pid_t;
    // Send SIGTERM to the process group first.
    let rc = unsafe { libc::killpg(pgid, libc::SIGTERM) };
    if rc == -1 {
        let err = std::io::Error::last_os_error();
        // On macOS, killpg on an exiting/zombie group can return EPERM;
        // still attempt direct child kill as fallback.
        if err.raw_os_error() == Some(libc::EPERM) {
            let _ = child.kill();
        }
        return;
    }

    let grace_deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < grace_deadline {
        if let Ok(Some(_)) = child.try_wait() {
            // Child exited; verify no grandchildren remain in the group.
            let probe = unsafe { libc::killpg(pgid, 0) };
            if probe == -1 {
                let err = std::io::Error::last_os_error();
                if matches!(err.raw_os_error(), Some(libc::ESRCH | libc::EPERM)) {
                    return;
                }
            }
        }
        thread::sleep(Duration::from_millis(50));
    }

    unsafe {
        let _ = libc::killpg(pgid, libc::SIGKILL);
    }
    let _ = child.kill();
}

#[cfg(windows)]
fn terminate_process_tree(child: &mut Child, win_job: Option<&windows_job::JobGuard>) {
    if let Some(job) = win_job {
        job.terminate(EXIT_TIMEOUT as u32);
    }
    let _ = child.kill();
}

#[cfg(windows)]
mod windows_job {
    use std::mem::{size_of, zeroed};
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject,
    };

    pub struct JobGuard {
        handle: HANDLE,
    }

    impl JobGuard {
        pub fn attach(child: &Child) -> Option<Self> {
            unsafe {
                let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if handle.is_null() {
                    return None;
                }
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let ok = SetInformationJobObject(
                    handle,
                    JobObjectExtendedLimitInformation,
                    (&raw const info).cast(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                if ok == 0 {
                    CloseHandle(handle);
                    return None;
                }
                let proc_handle = child.as_raw_handle() as HANDLE;
                if AssignProcessToJobObject(handle, proc_handle) == 0 {
                    CloseHandle(handle);
                    return None;
                }
                Some(Self { handle })
            }
        }

        pub fn terminate(&self, exit_code: u32) {
            unsafe {
                let _ = TerminateJobObject(self.handle, exit_code);
            }
        }
    }

    impl Drop for JobGuard {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.handle);
            }
        }
    }
}

fn exit_code_from_status(status: std::process::ExitStatus) -> i32 {
    if let Some(code) = status.code() {
        return code;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = status.signal() {
            return 128 + sig;
        }
    }
    EXIT_RUNNER_ERROR
}

fn log_display(log_path: &Option<PathBuf>, keep: bool, initial: &str) -> String {
    match log_path {
        Some(p) => p.display().to_string(),
        None if !keep && initial != "unavailable" => "deleted".into(),
        None => "unavailable".into(),
    }
}

#[allow(clippy::too_many_arguments)]
fn format_summary(
    label: &str,
    exit_code: i32,
    duration_secs: f64,
    total_lines: usize,
    head_lines: &[(usize, String)],
    tail_lines: &[(usize, String)],
    diag_lines: &[(usize, String)],
    log_disp: String,
    max_bytes: usize,
    pass_tail: usize,
) -> String {
    let status = if exit_code == 0 { "PASS" } else { "FAIL" };
    let header = format!(
        "kith check: {status} label={label} exit={exit_code} duration={duration_secs:.2}s lines={total_lines} log={log_disp}\n"
    );

    let budget = max_bytes.saturating_sub(header.len());
    if budget < 64 {
        return header;
    }

    let mut body = String::new();
    if exit_code == 0 {
        let start = tail_lines.len().saturating_sub(pass_tail);
        let slice = &tail_lines[start..];
        if !slice.is_empty() {
            let formatted: Vec<String> = slice
                .iter()
                .map(|(n, l)| format!("  {n:>5}: {l}"))
                .collect();
            let fitted = fit_lines_from_end(&formatted, budget.saturating_sub(32));
            if !fitted.is_empty() {
                body.push_str("--- tail ---\n");
                for line in fitted {
                    body.push_str(&line);
                    body.push('\n');
                }
            }
        }
    } else {
        let mut remaining = budget;

        if !diag_lines.is_empty() && remaining > 128 {
            let section_budget = remaining / 3;
            let formatted: Vec<String> = diag_lines
                .iter()
                .map(|(n, l)| format!("  {n:>5}: {l}"))
                .collect();
            let fitted = fit_lines_from_start(&formatted, section_budget);
            if !fitted.is_empty() {
                let sec = format!("--- diagnostics ---\n{}\n", fitted.join("\n"));
                remaining = remaining.saturating_sub(sec.len());
                body.push_str(&sec);
            }
        }

        if !head_lines.is_empty() && remaining > 128 {
            let section_budget = remaining / 3;
            let formatted: Vec<String> = head_lines
                .iter()
                .map(|(n, l)| format!("  {n:>5}: {l}"))
                .collect();
            let fitted = fit_lines_from_start(&formatted, section_budget);
            if !fitted.is_empty() {
                let sec = format!("--- head ---\n{}\n", fitted.join("\n"));
                remaining = remaining.saturating_sub(sec.len());
                body.push_str(&sec);
            }
        }

        if !tail_lines.is_empty() && remaining > 64 {
            let formatted: Vec<String> = tail_lines
                .iter()
                .map(|(n, l)| format!("  {n:>5}: {l}"))
                .collect();
            let fitted = fit_lines_from_end(&formatted, remaining.saturating_sub(24));
            if !fitted.is_empty() {
                body.push_str("--- tail ---\n");
                for line in fitted {
                    body.push_str(&line);
                    body.push('\n');
                }
            }
        }
    }

    format!("{header}{body}")
}

fn fit_lines_from_start(lines: &[String], budget: usize) -> Vec<String> {
    let mut selected = Vec::new();
    let mut used = 0usize;
    let line_cap = budget.clamp(64, 512);
    for line in lines {
        let item = truncate_line_bytes(line, line_cap);
        let cost = item.len() + 1;
        if used + cost > budget {
            break;
        }
        used += cost;
        selected.push(item);
    }
    selected
}

fn fit_lines_from_end(lines: &[String], budget: usize) -> Vec<String> {
    let mut selected = Vec::new();
    let mut used = 0usize;
    let line_cap = budget.clamp(64, 512);
    for line in lines.iter().rev() {
        let item = truncate_line_bytes(line, line_cap);
        let cost = item.len() + 1;
        if used + cost > budget {
            break;
        }
        used += cost;
        selected.push(item);
    }
    selected.reverse();
    selected
}

fn truncate_line_bytes(line: &str, limit: usize) -> String {
    if line.len() <= limit {
        return line.to_string();
    }
    let suffix = " ...";
    let target = limit.saturating_sub(suffix.len());
    let mut cut = target.min(line.len());
    while cut > 0 && !line.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}{suffix}", &line[..cut])
}

/// Strip ANSI CSI (`\x1b[...`) and OSC (`\x1b]...(\x07|\x1b\\)`) sequences without regex.
pub fn strip_ansi(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == 0x1b && i + 1 < bytes.len() {
            match bytes[i + 1] {
                b'[' => {
                    i += 2;
                    while i < bytes.len() && !(0x40..=0x7e).contains(&bytes[i]) {
                        i += 1;
                    }
                    if i < bytes.len() {
                        i += 1;
                    }
                    continue;
                }
                b']' => {
                    i += 2;
                    while i < bytes.len() {
                        if bytes[i] == 0x07 {
                            i += 1;
                            break;
                        }
                        if bytes[i] == 0x1b && i + 1 < bytes.len() && bytes[i + 1] == b'\\' {
                            i += 2;
                            break;
                        }
                        i += 1;
                    }
                    continue;
                }
                _ => {
                    i += 2;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn is_diagnostic_line(line: &str) -> bool {
    line.contains("error[")
        || line.contains("error:")
        || line.contains("ERROR")
        || line.contains("FAILED")
        || line.starts_with("FAIL")
        || line.contains("panicked at")
        || line.starts_with("Traceback (most recent call last):")
        || line.contains("AssertionError")
        || line.contains("Segmentation fault")
        || line.contains("undefined reference")
        || line.contains("cannot find")
        || line.contains("fatal:")
}

fn slug(text: &str, max_len: usize) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in text.chars() {
        if ch.is_ascii_alphanumeric() || ch == '.' || ch == '_' || ch == '-' {
            out.push(ch);
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    let trimmed = out.trim_matches(['.', '-']);
    if trimmed.is_empty() {
        "check".into()
    } else {
        trimmed.chars().take(max_len).collect()
    }
}

fn default_label(cmd: &[String]) -> String {
    let head = Path::new(&cmd[0])
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&cmd[0]);
    if cmd.len() >= 2 && !cmd[1].starts_with('-') {
        slug(&format!("{head}-{}", cmd[1]), 40)
    } else {
        slug(head, 40)
    }
}

fn worktree_key(cwd: &Path) -> String {
    let real = cwd.canonicalize().unwrap_or_else(|_| cwd.to_path_buf());
    let digest = sha256_hex(real.to_string_lossy().as_bytes());
    let name = real
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("worktree");
    format!("{}-{}", slug(name, 24), &digest[..12])
}

fn resolve_log_dir(cwd: &Path) -> Option<PathBuf> {
    let base = if let Ok(custom) = std::env::var("KITH_CHECK_DIR") {
        let trimmed = custom.trim();
        if trimmed.is_empty() {
            default_check_log_base()?
        } else {
            let p = PathBuf::from(trimmed);
            if p.is_absolute() { p } else { cwd.join(p) }
        }
    } else {
        default_check_log_base()?
    };

    ensure_private_dir(&base)?;
    let wt_dir = base.join(worktree_key(cwd));
    ensure_private_dir(&wt_dir)?;
    Some(wt_dir)
}

fn default_check_log_base() -> Option<PathBuf> {
    #[cfg(unix)]
    {
        let uid = unsafe { libc::getuid() };
        let tmp = std::env::temp_dir();
        Some(tmp.join(format!("kith-check-{uid}")))
    }
    #[cfg(windows)]
    {
        dirs::data_local_dir().map(|d| d.join("kith").join("check-logs"))
    }
}

fn ensure_private_dir(path: &Path) -> Option<()> {
    fs::create_dir_all(path).ok()?;
    let meta = fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return None;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let uid = unsafe { libc::getuid() };
        if meta.uid() != uid {
            return None;
        }
        if meta.permissions().mode() & 0o077 != 0 {
            fs::set_permissions(path, fs::Permissions::from_mode(0o700)).ok()?;
        }
    }
    Some(())
}

fn open_log_file(log_dir: &Path, label: &str) -> Option<(File, PathBuf)> {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let pid = std::process::id();
    let clean = slug(label, 24);

    for attempt in 0..100 {
        let suffix = if attempt == 0 {
            String::new()
        } else {
            format!("-{attempt}")
        };
        let candidate = log_dir.join(format!("{ts}-{pid}-{clean}{suffix}.log"));
        let mut oo = OpenOptions::new();
        oo.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            oo.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        }
        match oo.open(&candidate) {
            Ok(f) => return Some((f, candidate)),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(_) => return None,
        }
    }
    None
}

fn prune_logs(log_dir: &Path, keep_path: Option<&Path>) {
    let now = SystemTime::now();
    let Ok(entries) = fs::read_dir(log_dir) else {
        return;
    };
    let mut completed: Vec<(SystemTime, PathBuf)> = Vec::new();

    for entry in entries.flatten() {
        let path = entry.path();
        if keep_path == Some(path.as_path()) {
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) != Some("log") {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.is_file() || meta.file_type().is_symlink() {
            continue;
        }
        if let Some(pid) = parse_log_pid(&path)
            && pid_is_alive(pid)
        {
            continue;
        }
        let mtime = meta.modified().unwrap_or(UNIX_EPOCH);
        completed.push((mtime, path));
    }

    completed.sort_by_key(|a| std::cmp::Reverse(a.0));
    for (idx, (mtime, path)) in completed.into_iter().enumerate() {
        let age = now.duration_since(mtime).unwrap_or_default().as_secs();
        if idx >= MAX_RETAINED_LOGS || age > MAX_LOG_AGE_SECS {
            let _ = fs::remove_file(path);
        }
    }
}

fn parse_log_pid(path: &Path) -> Option<u32> {
    let name = path.file_name()?.to_str()?;
    let mut parts = name.split('-');
    let _ts = parts.next()?;
    let pid_str = parts.next()?;
    pid_str.parse::<u32>().ok()
}

fn pid_is_alive(pid: u32) -> bool {
    if pid == 0 {
        return false;
    }
    #[cfg(unix)]
    {
        let rc = unsafe { libc::kill(pid as libc::pid_t, 0) };
        if rc == 0 {
            return true;
        }
        matches!(
            std::io::Error::last_os_error().raw_os_error(),
            Some(libc::EPERM)
        )
    }
    #[cfg(not(unix))]
    {
        pid == std::process::id()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_ansi_removes_csi_and_osc() {
        let raw = "\x1b[31merror:\x1b[0m \x1b]0;title\x07boom";
        assert_eq!(strip_ansi(raw), "error: boom");
    }

    #[test]
    fn truncate_preserves_utf8_boundaries() {
        let s = "hello — world 🚀🚀🚀";
        let out = truncate_line_bytes(s, 14);
        assert!(out.len() <= 14);
        assert!(out.ends_with(" ..."));
    }
}
