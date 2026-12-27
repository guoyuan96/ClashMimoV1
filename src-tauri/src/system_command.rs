//! Small, centralized wrappers for external process execution.
use std::io::{BufReader, Read};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// 普通外部命令的默认硬超时（P0-006）：networksetup/route/ps/lsof/launchctl 等都可能卡住，
/// 无超时的 Command::output() 会把退出清理、看门狗、系统代理开关一起拖死。
pub(super) const DEFAULT_CMD_TIMEOUT_SECS: u64 = 10;

pub(super) fn run_cmd(cmd: &str, args: &[&str]) -> (bool, String) {
    match run_cmd_timeout(cmd, args, DEFAULT_CMD_TIMEOUT_SECS) {
        Ok(output) => (true, output),
        Err(e) => (false, e),
    }
}

/// 需要用户交互的命令（如 osascript 弹管理员授权框）：不能按秒超时，保留阻塞读取。
/// 失败必须带退出码 + stderr：osascript 的报错（含用户取消 -128）全在 stderr，
/// 只取 stdout 会让 error.log 只剩空原因，无法区分授权取消与安装脚本失败
/// （真机 2026-12-27 19:41 TUN 助手安装失败日志为空即此因）。
pub(super) fn run_cmd_interactive(cmd: &str, args: &[&str]) -> (bool, String) {
    match Command::new(cmd).args(args).output() {
        Ok(o) if o.status.success() => (true, String::from_utf8_lossy(&o.stdout).to_string()),
        Ok(o) => {
            let stderr = String::from_utf8_lossy(&o.stderr);
            let stdout = String::from_utf8_lossy(&o.stdout);
            let detail = [stderr.trim(), stdout.trim()].into_iter()
                .filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
            (false, format!("退出码 {:?}：{}", o.status.code(),
                if detail.is_empty() { "（无输出）".to_string() } else { detail }))
        }
        Err(e) => (false, format!("启动命令失败（{}）：{}", cmd, e)),
    }
}

/// Run a command with a hard deadline. Failure is distinct from successful empty stdout.
pub(super) fn run_cmd_timeout(cmd: &str, args: &[&str], secs: u64) -> Result<String, String> {
    let mut child = Command::new(cmd).args(args).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()
        .map_err(|e| format!("启动命令失败（{}）：{}", cmd, e))?;
    // 并发消费 stdout，避免子进程写满管道后无法退出、父进程却一直 try_wait 的死锁。
    let stdout = match child.stdout.take() {
        Some(s) => s,
        None => { let _ = child.kill(); let _ = child.wait(); return Err(format!("命令没有 stdout 管道（{}）", cmd)); }
    };
    let reader = match std::thread::Builder::new().name("cmd-stdout-reader".into()).spawn(move || {
        let mut out = Vec::new();
        let mut r = BufReader::new(stdout);
        r.read_to_end(&mut out).map(|_| out)
    }) {
        Ok(h) => h,
        Err(e) => {
            // 读线程创建失败：没人消费 stdout 管道，子进程可能卡在写满 64KB；立刻停掉并报错
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("创建命令输出读取线程失败（{}）：{}", cmd, e));
        }
    };
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let bytes = reader.join().map_err(|_| format!("读取命令输出线程异常退出（{}）", cmd))?
                    .map_err(|e| format!("读取命令输出失败（{}）：{}", cmd, e))?;
                let output = String::from_utf8_lossy(&bytes).to_string();
                if status.success() { return Ok(output); }
                return Err(format!("命令执行失败（{}，退出码 {:?}）：{}", cmd, status.code(), output.trim()));
            }
            Ok(None) if start.elapsed() < Duration::from_secs(secs) => std::thread::sleep(Duration::from_millis(50)),
            Ok(None) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                return Err(format!("命令执行超时（{}，超过 {} 秒）", cmd, secs));
            }
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                let _ = reader.join();
                return Err(format!("等待命令结束失败（{}）：{}", cmd, e));
            }
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn command_captures_stdout() {
        let (ok, output) = run_cmd("/bin/sh", &["-c", "printf vcm-ok"]);
        assert!(ok);
        assert_eq!(output, "vcm-ok");
    }

    #[test]
    fn interactive_failure_captures_stderr_and_code() {
        // osascript 取消/报错都在 stderr；只取 stdout 会丢原因（2026-12-27 TUN 助手真机）
        let (ok, output) = run_cmd_interactive("/bin/sh", &["-c", "echo 'User canceled. (-128)' >&2; exit 1"]);
        assert!(!ok);
        assert!(output.contains("退出码 Some(1)") && output.contains("(-128)"), "{}", output);
    }

    #[test]
    fn command_nonzero_exit_is_failure_with_code() {
        let (ok, output) = run_cmd("/bin/sh", &["-c", "printf boom; exit 3"]);
        assert!(!ok);
        assert!(output.contains("命令执行失败") && output.contains("退出码 Some(3)") && output.contains("boom"), "{}", output);
    }

    #[test]
    fn command_has_default_timeout_when_explicit_deadline_is_tiny() {
        // 用显式 0 秒验证同一条超时路径；run_cmd 的默认 10 秒只是把同一个函数换了截止时间
        let err = run_cmd_timeout("/bin/sh", &["-c", "sleep 2"], 0).unwrap_err();
        assert!(err.contains("超时"));
    }

    #[test]
    fn timeout_command_captures_stdout_without_deadlock() {
        let output = run_cmd_timeout("/bin/sh", &["-c", "printf ready; sleep 0.1"], 2).unwrap();
        assert_eq!(output, "ready");
    }

    #[test]
    fn timeout_command_distinguishes_timeout_and_nonzero_exit() {
        let timeout = run_cmd_timeout("/bin/sh", &["-c", "sleep 2"], 0).unwrap_err();
        assert!(timeout.contains("超时"));
        let failure = run_cmd_timeout("/bin/sh", &["-c", "printf failed; exit 7"], 2).unwrap_err();
        assert!(failure.contains("退出码 Some(7)") && failure.contains("failed"));
    }

    #[test]
    fn timeout_kills_and_reaps_child_then_returns_promptly() {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let pidfile = std::env::temp_dir().join(format!("vcm-cmd-pid-{}-{}", std::process::id(), nanos));
        let script = format!("echo $$ > '{}'; exec /bin/sleep 30", pidfile.display());
        let start = Instant::now();
        let err = run_cmd_timeout("/bin/sh", &["-c", &script], 1).unwrap_err();
        assert!(err.contains("命令执行超时") && err.contains("超过 1 秒"), "{}", err);
        assert!(start.elapsed() < Duration::from_secs(5), "超时后应立即返回：{:?}", start.elapsed());
        let pid = std::fs::read_to_string(&pidfile).unwrap().trim().to_string();
        assert!(!pid.is_empty());
        let (alive, _) = run_cmd("/bin/ps", &["-p", &pid, "-o", "command="]);
        assert!(!alive, "子进程 {} 应已被 kill+wait 回收，不能留下孤儿", pid);
        let _ = std::fs::remove_file(&pidfile);
    }

}
