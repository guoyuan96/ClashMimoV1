fn port_free(port: u16) -> bool {
    if std::net::TcpListener::bind(("127.0.0.1", port)).is_ok() { return true; }
    // bind 失败不等于有人监听：控制口 19092 刚关连接会进 TIME_WAIT 约 30 秒，
    // 无 SO_REUSEADDR 的 bind 必失败，但新内核能正常监听。真机只报 19092 冲突、
    // lsof 查无监听就是这个误判。连接探测：连得上才算真占用，连不上（拒绝）算空闲。
    let addr: std::net::SocketAddr = format!("127.0.0.1:{}", port).parse().unwrap();
    std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(300)).is_err()
}
fn udp_port_free(port: u16) -> bool {
    std::net::UdpSocket::bind(("127.0.0.1", port)).is_ok()
}
fn port_conflict_error(occupied: &[u16]) -> String {
    format!("端口冲突：{} 已被占用（可能是另一个 VueClashMimoV1 或残留内核还在运行），内核未启动；先 Cmd+Q 完全退出旧版再试",
        occupied.iter().map(|p| p.to_string()).collect::<Vec<_>>().join("、"))
}
fn occupied_core_ports(shared: &SharedState) -> Vec<u16> {
    let mixed = state_port(shared) as u16;
    let mut occupied: Vec<u16> = Vec::new();
    for p in [mixed, CONTROL_PORT] {
        if !port_free(p) && !occupied.contains(&p) { occupied.push(p); }
    }
    if !udp_port_free(DNS_PORT) && !occupied.contains(&DNS_PORT) { occupied.push(DNS_PORT); }
    occupied
}
// kill 是异步的：root TUN 内核收到信号后还要拆虚拟网卡，端口几秒后才释放。
// 不等释放就起新内核/恢复系统代理，必然报 47617/19092/1055 端口冲突（真机 23:15 实证）。
fn wait_ports_free(shared: &SharedState, secs: u64) -> bool {
    let start = Instant::now();
    loop {
        if occupied_core_ports(shared).is_empty() { return true; }
        if start.elapsed() > Duration::from_secs(secs) { return occupied_core_ports(shared).is_empty(); }
        std::thread::sleep(Duration::from_millis(200));
    }
}
// 端口被占先回收自己的残留内核，不要直接报冲突让用户 Cmd+Q：
// 1) 特权助手 stop（免密，杀 pidfile 记录的 root TUN 内核）；
// 2) lsof 找监听本应用专属端口的进程，命令行确属本应用 mihomo 才 kill（同用户直接杀，
//    root 残留且助手不可用才 osascript 提权杀一次）。V1/Clash Verge 端口不同，不会误杀。
// P0-006：PID 复用保护——只回收命令行精确锚定本应用配置目录的内核进程：
// 可执行文件 basename 必须是 mihomo/mihomo-* 或 gptv1 root 内核，且参数恰为
// `-d <...>/Library/Application Support/VueClashMimoV1/mihomo` 且无多余参数。
// 旧写法只查子串 mihomo+VueClashMimoV1，编辑器打开本应用配置、别家同名目录都会误判误杀。
fn is_own_core_cmdline(cmd: &str) -> bool {
    let cmd = cmd.trim();
    let Some((exe, dir)) = cmd.split_once(" -d ") else { return false; };
    if !dir.ends_with("/Library/Application Support/VueClashMimoV1/mihomo") { return false; }
    if dir.contains(" -d ") || dir.contains('\n') { return false; }
    let base = exe.rsplit('/').next().unwrap_or(exe);
    base == "com.guoyuan.vueclashmimo.gptv1.kernel" || base == "mihomo" || base.starts_with("mihomo-")
}
fn reclaim_stale_core(shared: &SharedState, occupied: &[u16]) -> bool {
    push_log(shared, &format!("level=warning 端口 {} 被占，先回收残留内核再启动",
        occupied.iter().map(|p| p.to_string()).collect::<Vec<_>>().join("、")));
    let (ok, _) = run_tun_helper(&["stop"]);
    if ok && wait_ports_free(shared, 5) {
        push_log(shared, "残留 TUN 内核已由特权助手停止，端口已释放");
        return true;
    }
    // 多轮回收：TERM 后等释放，没退再 KILL；root 残留每轮再请助手 stop（免密）
    for round in 0..3 {
        if occupied_core_ports(shared).is_empty() { break; }
        let _ = run_tun_helper(&["stop"]);
        for p in occupied {
            if *p == DNS_PORT { continue; }
            let (_, out) = run_cmd("/usr/sbin/lsof", &["-nP", &format!("-iTCP:{}", p), "-sTCP:LISTEN", "-t"]);
            for line in out.lines() {
                let pid: u32 = match line.trim().parse() { Ok(v) if v > 0 => v, _ => continue };
                let (_, cmd) = run_cmd("/bin/ps", &["-p", &pid.to_string(), "-o", "command="]);
                if !is_own_core_cmdline(&cmd) {
                    push_log(shared, &format!("level=warning 端口 {} 占用进程 pid={} 不是本应用内核，未动它：{}", p, pid, cmd.trim()));
                    continue;
                }
                push_log(shared, &format!("回收残留内核 pid={}（端口 {}，第{}轮）", pid, p, round + 1));
                // root 残留只能靠特权助手 stop（上面已试）；绝不回退 osascript 弹密码
                if round < 2 { let _ = run_cmd("/bin/kill", &[&pid.to_string()]); }
                else { let _ = run_cmd("/bin/kill", &["-9", &pid.to_string()]); }
            }
        }
        if wait_ports_free(shared, 4) { break; }
    }
    if wait_ports_free(shared, 5) {
        push_log(shared, "残留内核已回收，端口已释放");
        true
    } else {
        false
    }
}
// TUN 特权助手（对标 Clash Verge 的 LaunchDaemon helper）：首次开启 TUN 时输一次管理员密码，
// 把 root 助手脚本 + root 属主的内核副本装到 /Library/PrivilegedHelperTools，sudoers 只免密
// start/stop/status 三个无参子命令（sudoers 写死参数=精确匹配，多带任何参数 sudo 直接拒绝，
// 另加 Defaults env_reset/!setenv/secure_path）。助手不接收调用方传入的任何可执行文件/目录/日志参数，
// 只运行安装时由管理员权限写入的 root 内核副本，配置/日志目录按 SUDO_USER 推导并逐级校验
// home/Library/Application Support/数据目录/配置目录/日志目录的属主/非符号链接/非组或其他可写，
// config.yaml 同样校验；认领/停止只认命令行精确等于 `<root内核> -d <本用户配置目录>`
// （或旧版 mihomo/mihomo-* 同参数形态），子串命中一律不算——修复 2026-12-23 扫描发现的 P0 与
// 2026-12-27 专项审计：旧版 sudoers 任意参数、USER 环境变量可伪造 ALL 写入 sudoers、
// 裸 cat/rm 依赖 PATH、父目录符号链接可把 root 内核配置目录引到别处、子串匹配可误杀/误认领。
const TUN_HELPER_PATH: &str = "/Library/PrivilegedHelperTools/com.guoyuan.vueclashmimo.gptv1.helper";
const TUN_HELPER_KERNEL: &str = "/Library/PrivilegedHelperTools/com.guoyuan.vueclashmimo.gptv1.kernel";
// P0-006：特权助手命令单独用更长的 20 秒硬超时（stop 要等内核退出并 KILL 重试，start 要拉起 root 内核，
// 都比普通 networksetup 慢），仍是硬截止，不会无限阻塞退出清理。
const TUN_HELPER_TIMEOUT_SECS: u64 = 20;
fn run_tun_helper(args: &[&str]) -> (bool, String) {
    let mut full: Vec<&str> = Vec::with_capacity(args.len() + 2);
    full.push("-n");
    full.push(TUN_HELPER_PATH);
    full.extend_from_slice(args);
    match run_cmd_timeout("/usr/bin/sudo", &full, TUN_HELPER_TIMEOUT_SECS) {
        Ok(out) => (true, out),
        Err(e) => (false, e),
    }
}
const TUN_HELPER_SCRIPT: &str = r##"#!/bin/sh
# com.guoyuan.vueclashmimo.gptv1.helper v5 - VueClashMimoV1 TUN privileged helper (hardened)
# 只认本应用配置：不接收任何路径参数；配置目录按 SUDO_USER 推导并逐级校验；
# 认领/停止只认命令行精确等于 "<root内核> -d <本用户配置目录>"（旧版 mihomo 同形态兼容）。
PATH=/usr/bin:/bin:/usr/sbin:/sbin
export PATH
umask 022
unset IFS
PIDFILE=/var/run/com.guoyuan.vueclashmimo.gptv1.tun.pid
KERNEL=/Library/PrivilegedHelperTools/com.guoyuan.vueclashmimo.gptv1.kernel
HELPER_DIR=/Library/PrivilegedHelperTools
dir=""
gw_perm() {
  /usr/bin/perl -e 'exit(((stat($ARGV[0]))[2] & 0022) ? 0 : 1)' "$1" 2>/dev/null
}
valid_pid() {
  case "$1" in ''|*[!0-9]*) return 1;; esac
  [ "$1" -gt 1 ] && [ "$1" != "$$" ]
}
resolve_dirs() {
  u="$SUDO_USER"
  case "$u" in ''|root|ALL|*[!A-Za-z0-9._-]*) return 1;; esac
  case "$u" in [A-Za-z_]*) ;; *) return 1;; esac
  uid=$(/usr/bin/id -u "$u" 2>/dev/null) || return 1
  [ -n "$uid" ] && [ "$uid" != "0" ] || return 1
  home=$(/usr/bin/dscl . -read "/Users/$u" NFSHomeDirectory 2>/dev/null | /usr/bin/sed -n 's/^NFSHomeDirectory: //p')
  case "$home" in /*) ;; *) return 1;; esac
  case "$home" in */../*|*/..|*//*) return 1;; esac
  [ "$home" != "/" ] || return 1
  base="$home/Library/Application Support/VueClashMimoV1"
  dir="$base/mihomo"
  logs="$base/logs"; log="$logs/core.log"
  for p in "$home" "$home/Library" "$home/Library/Application Support" "$base" "$dir" "$logs"; do
    if [ ! -d "$p" ] || [ -L "$p" ] || [ "$(/usr/bin/stat -f %Su "$p" 2>/dev/null)" != "$u" ] || gw_perm "$p"; then
      dir=""; return 1
    fi
  done
  return 0
}
is_own_cmd() {
  if [ -n "$dir" ]; then
    case "$1" in
      "$KERNEL -d $dir") return 0;;
      */mihomo" -d $dir") return 0;;
      */mihomo-*" -d $dir") return 0;;
      *) return 1;;
    esac
  fi
  # 目录推导失败时（数据目录被删等）仅供 stop/status 清理兜底：
  # 仍须锚定 root 内核/mihomo 可执行文件 + 本应用配置目录后缀，子串命中不算。
  case "$1" in
    "$KERNEL -d "*/"Library/Application Support/VueClashMimoV1/mihomo") return 0;;
    */mihomo" -d "*/"Library/Application Support/VueClashMimoV1/mihomo") return 0;;
    */mihomo-*" -d "*/"Library/Application Support/VueClashMimoV1/mihomo") return 0;;
    *) return 1;;
  esac
}
alive_pid() {
  [ -f "$PIDFILE" ] && [ ! -L "$PIDFILE" ] || return 1
  pid=$(/bin/cat "$PIDFILE" 2>/dev/null)
  valid_pid "$pid" || return 1
  uid=$(/bin/ps -p "$pid" -o uid= 2>/dev/null | /usr/bin/tr -d ' ')
  [ "$uid" = "0" ] || return 1
  cmd=$(/bin/ps -p "$pid" -o command= 2>/dev/null) || return 1
  is_own_cmd "$cmd" || return 1
  echo "$pid"
}
scan_pids() {
  /bin/ps -axo pid=,uid=,command= | while read -r pid uid cmd; do
    valid_pid "$pid" || continue
    [ "$uid" = "0" ] || continue
    is_own_cmd "$cmd" && echo "$pid"
  done
}
write_pidfile() {
  /bin/rm -f "$PIDFILE" 2>/dev/null
  ( set -C; echo "$1" > "$PIDFILE" ) 2>/dev/null || true
}
[ $# -eq 1 ] || { echo "usage: start|stop|status" >&2; exit 2; }
case "$1" in
  status)
    hash=$(/usr/bin/shasum -a 256 "$KERNEL" 2>/dev/null | /usr/bin/awk '{print $1}')
    if [ -z "$hash" ]; then echo "kernel hash unavailable" >&2; exit 3; fi
    resolve_dirs || dir=""
    if pid=$(alive_pid); then echo "running $pid v5 $hash"; else echo "stopped v5 $hash"; fi
    ;;
  start)
    resolve_dirs || { echo "bad user or app dir" >&2; exit 2; }
    [ ! -L "$log" ] || { echo "symlink log" >&2; exit 2; }
    # 核心日志被轮转/删除的瞬间不能直接判启动失败：用 noclobber 独占创建（O_EXCL，遇已存在/符号链接即失败），再交给用户
    if [ ! -e "$log" ]; then
      ( set -C; : > "$log" ) 2>/dev/null || { echo "cannot create log" >&2; exit 2; }
      /usr/sbin/chown "$u" "$log" && /bin/chmod 600 "$log" || { echo "cannot own log" >&2; exit 2; }
    fi
    [ -f "$log" ] && [ ! -L "$log" ] && [ "$(/usr/bin/stat -f %Su "$log")" = "$u" ] || { echo "bad log file" >&2; exit 2; }
    gw_perm "$log" && { echo "log writable by group/other" >&2; exit 2; }
    for cfg in "$dir/config.yaml" "$dir/config.yml"; do
      if [ -e "$cfg" ] || [ -L "$cfg" ]; then
        [ -f "$cfg" ] && [ ! -L "$cfg" ] && [ "$(/usr/bin/stat -f %Su "$cfg")" = "$u" ] || { echo "bad config file" >&2; exit 2; }
        gw_perm "$cfg" && { echo "config writable by group/other" >&2; exit 2; }
      fi
    done
    [ -d "$HELPER_DIR" ] && [ ! -L "$HELPER_DIR" ] && [ "$(/usr/bin/stat -f %Su "$HELPER_DIR")" = "root" ] || { echo "bad helper dir" >&2; exit 3; }
    gw_perm "$HELPER_DIR" && { echo "helper dir writable by group/other" >&2; exit 3; }
    [ -f "$KERNEL" ] && [ ! -L "$KERNEL" ] && [ -x "$KERNEL" ] || { echo "kernel missing, reinstall helper" >&2; exit 3; }
    [ "$(/usr/bin/stat -f %Su "$KERNEL")" = "root" ] || { echo "bad kernel owner" >&2; exit 3; }
    [ "$(/usr/bin/stat -f %Sg "$KERNEL")" = "wheel" ] || { echo "bad kernel group" >&2; exit 3; }
    gw_perm "$KERNEL" && { echo "kernel writable by group/other" >&2; exit 3; }
    if pid=$(alive_pid); then echo "$pid"; exit 0; fi
    # pidfile 丢失的残留 root 内核：只认领命令行精确锚定本用户配置目录的，而不是再起一个撞端口
    for pid in $(scan_pids); do write_pidfile "$pid"; echo "$pid"; exit 0; done
    /usr/bin/perl -e 'use POSIX qw(setsid); setsid(); exec @ARGV' "$KERNEL" -d "$dir" >> "$log" 2>&1 < /dev/null &
    pid=$!
    write_pidfile "$pid"
    echo "$pid"
    ;;
  stop)
    resolve_dirs || dir=""
    if pid=$(alive_pid); then /bin/kill "$pid" 2>/dev/null || true; fi
    # pidfile 丢失的残留也一并停：只杀 root 属主且命令行精确锚定本应用配置目录的内核。
    for pid in $(scan_pids); do valid_pid "$pid" && /bin/kill "$pid" 2>/dev/null || true; done
    i=0
    while [ "$i" -lt 50 ]; do
      remaining=$(scan_pids)
      [ -z "$remaining" ] && break
      /bin/sleep 0.1
      i=$((i + 1))
    done
    remaining=$(scan_pids)
    if [ -n "$remaining" ]; then
      for pid in $remaining; do valid_pid "$pid" && /bin/kill -9 "$pid" 2>/dev/null || true; done
      /bin/sleep 0.2
      remaining=$(scan_pids)
    fi
    [ -z "$remaining" ] || { echo "kernel stop timeout: $remaining" >&2; exit 4; }
    /bin/rm -f "$PIDFILE"
    echo ok
    ;;
  *) echo "usage: start|stop|status" >&2; exit 2;;
esac
"##;
// 助手版本：v5 输出 stopped v5 <sha256> / running <pid> v5 <sha256>，绑定当前 root 内核副本；
// v1-v4 旧助手仅用于发现/迁移；启用 TUN 前会升级为 v5 并校验内核哈希，TUN 关时旧助手不再以 root 常驻。
fn parse_tun_helper_status(out: &str) -> Option<(u8, String)> {
    let p: Vec<&str> = out.split_whitespace().collect();
    let (version_idx, hash_idx) = match p.as_slice() {
        ["stopped", version, _hash] if version.starts_with('v') => (1, 2),
        ["running", _pid, version, _hash] if version.starts_with('v') => (2, 3),
        _ => return None,
    };
    let version = p[version_idx].strip_prefix('v')?.parse::<u8>().ok()?;
    if !(1..=5).contains(&version) { return None; }
    let hash = p[hash_idx];
    if version >= 4 && (hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit())) { return None; }
    Some((version, hash.to_ascii_lowercase()))
}
fn tun_helper_status() -> Option<(u8, String)> {
    if !Path::new(TUN_HELPER_PATH).exists() { return None; }
    let (ok, out) = run_tun_helper(&["status"]);
    if !ok { return None; }
    parse_tun_helper_status(&out)
}
fn tun_helper_version() -> Option<u8> { tun_helper_status().map(|x| x.0) }
// 助手与 root 内核按内容哈希绑定；应用更新内核后必须同步升级 root 副本。
// 安装时脚本直接以内嵌受信任内容写入 root 临时文件，不再从用户可写目录 cp，
// 内核先复制到 root 临时文件并核对 SHA-256，再原子替换正式文件，消除安装链 TOCTOU。
fn ensure_tun_helper(shared: &SharedState, kernel_src: &Path) -> Result<bool, String> {
    if !kernel_src.is_file() { return Err(format!("找不到 mihomo 内核文件（无法安装 TUN 特权助手）：{}", kernel_src.display())); }
    let (hash_ok, hash_out) = run_cmd("/usr/bin/shasum", &["-a", "256", &kernel_src.to_string_lossy()]);
    let expected_hash = hash_out.split_whitespace().next().unwrap_or("").to_string();
    if !hash_ok || expected_hash.len() != 64 || !expected_hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("无法计算 mihomo 内核 SHA-256，拒绝安装特权助手".into());
    }
    if let Some((5, installed_hash)) = tun_helper_status() {
        // v5 助手已装且 sudo 免密可用：不再因应用内核更新/哈希不同重复弹管理员密码。
        // root 内核安装时已验 SHA-256 且 root 属主不可被普通用户改，沿用已装副本（同 Clash Verge 助手装一次）。
        if !installed_hash.eq_ignore_ascii_case(&expected_hash) {
            push_log(shared, "TUN 特权助手 v5 已安装，沿用已装 root 内核，不再要求管理员密码");
        }
        return Ok(true);
    }
    // sudoers 里的用户名绝不能取 $USER 环境变量：它可被调用方伪造为 ALL，
    // 写进 sudoers 就变成全体用户免密 root。只认真实 uid 的用户名（id -un），
    // 且拒绝 root/ALL 与非字母/下划线开头（%组、+netgroup 等 sudoers 特殊形态一律进不来）。
    let (id_ok, id_out) = run_cmd("/usr/bin/id", &["-un"]);
    let user = id_out.trim().to_string();
    let first_ok = user.chars().next().map(|c| c.is_ascii_alphabetic() || c == '_').unwrap_or(false);
    if !id_ok || !first_ok || user.len() > 64 || user == "root" || user == "ALL"
        || !user.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.') {
        return Ok(false);
    }
    let q = |x: &str| format!("'{}'", x.replace('\'', "'\\''"));
    let script_content = q(TUN_HELPER_SCRIPT);
    let kernel_path = q(&kernel_src.to_string_lossy());
    let shell_cmd = format!(
        "set -e; /bin/mkdir -p /Library/PrivilegedHelperTools; /usr/sbin/chown root:wheel /Library/PrivilegedHelperTools; /bin/chmod 755 /Library/PrivilegedHelperTools; kt={hk}.tmp.$$; ht={h}.tmp.$$; st=/etc/sudoers.d/vueclashmimo-gptv1.tmp.$$; /bin/rm -f \"$kt\" \"$ht\" \"$st\"; trap '/bin/rm -f \"$kt\" \"$ht\" \"$st\"' EXIT; /bin/cp {k} \"$kt\"; got=$(/usr/bin/shasum -a 256 \"$kt\" | /usr/bin/awk '{{print $1}}'); [ \"$got\" = {hash} ] || {{ echo 'mihomo source changed during privileged install' >&2; exit 5; }}; /usr/sbin/chown root:wheel \"$kt\"; /bin/chmod 755 \"$kt\"; /bin/mv -f \"$kt\" {hk}; /usr/bin/printf '%s' {script} > \"$ht\"; /usr/sbin/chown root:wheel \"$ht\"; /bin/chmod 755 \"$ht\"; /bin/sh -n \"$ht\"; /bin/mv -f \"$ht\" {h}; /usr/bin/printf '%s\\n%s\\n' 'Defaults!{h} env_reset, !setenv, secure_path=\"/usr/bin:/bin:/usr/sbin:/sbin\"' '{user} ALL=(root) NOPASSWD: {h} start, {h} stop, {h} status' > \"$st\"; /usr/sbin/chown root:wheel \"$st\"; /bin/chmod 440 \"$st\"; /usr/sbin/visudo -cf \"$st\"; /bin/mv -f \"$st\" /etc/sudoers.d/vueclashmimo-gptv1; /usr/sbin/visudo -cf /etc/sudoers.d/vueclashmimo-gptv1",
        hk = TUN_HELPER_KERNEL, h = TUN_HELPER_PATH, k = kernel_path, hash = q(&expected_hash), script = script_content, user = user);
    let osa = format!("do shell script {} with administrator privileges with prompt {}",
        serde_json::to_string(&shell_cmd).unwrap(),
        serde_json::to_string("ClashMimoV1 首次开启 TUN 需安装特权助手，请输入管理员密码（只输一次）").unwrap());
    // osascript 会弹管理员授权框等用户输入，不能套 10 秒命令超时（P0-006 明确区分交互命令）
    push_log(shared, "TUN 特权助手未安装，正在请求管理员授权（系统密码框）");
    let (ok, out) = crate::system_command::run_cmd_interactive("osascript", &["-e", &osa]);
    if !ok {
        // 区分授权取消与安装脚本失败：取消是 osascript -128，脚本失败带具体 stderr。
        // 旧写法只取 stdout，error.log 原因恒为空（真机 2026-12-27 19:41）。
        let cancelled = out.contains("(-128)") || out.contains("User canceled") || out.contains("用户已取消");
        push_log(shared, &format!("level=error TUN 特权助手{}：{}",
            if cancelled { "管理员授权被取消" } else { "安装/升级失败" }, out.trim()));
        return Err(if cancelled {
            "管理员授权被取消，未安装 TUN 特权助手，未开启虚拟网卡；再开 TUN 输一次密码即可，安装成功后以后不再输".into()
        } else {
            format!("TUN 特权助手安装失败（{}），未开启虚拟网卡；详情记入 error.log", out.trim())
        });
    }
    match tun_helper_status() {
        Some((5, installed)) if installed.eq_ignore_ascii_case(&expected_hash) => {
            push_log(shared, "TUN 特权助手 v5 已安装，root 内核 SHA-256 与应用内核一致");
            Ok(true)
        }
        _ => Err("特权助手安装后版本或内核 SHA-256 校验失败，已拒绝启动 TUN".into()),
    }
}
// 验证 TUN 真接管：utun 网卡带 198.20.0.1（mihomo TUN 地址跟 fake-ip-range 走，V2 段 198.20.0.1/16，
// 不是 V1/Clash Verge 的 198.18.0.1，写死 198.18 永远验不过）且默认路由 interface 是该 utun，轮询 5 秒
// macOS 上 mihomo auto-route 不改 default 路由，而是加分流路由走 utun。
// 具体拆法随 route-exclude-address 变：无排除是 0/1+128.0/1 两条；
// 本应用排除 127.0.0.0/8，真机 2026-12-22 12:14 netstat 实测拆成
// 1、2/7、4/6、8/5、16/4、32/3、64/2、128.0/1 等多条（网关 198.20.0.1），
// 只认两条 /1 照样永远验不过、把已接管的 TUN 回滚掉。
// 判定改按覆盖面算：走该 utun 的路由覆盖地址空间 >=90% 才算真接管；
// 另用 route get 8.8.8.8（只查路由表不发包）界面是该 utun 直接算。
// 纯函数解析三份文本，单测锁真机路由格式。
fn tun_takeover_iface(ifconfig: &str, netstat: &str, route_default: &str) -> Option<String> {
    let mut cur = String::new();
    let mut iface = String::new();
    for line in ifconfig.lines() {
        if !line.starts_with(char::is_whitespace) {
            cur = line.split(':').next().unwrap_or("").to_string();
        } else if cur.starts_with("utun") && line.contains("inet 198.20.0.1") {
            iface = cur.clone();
        }
    }
    if iface.is_empty() { return None; }
    if route_default.lines().any(|l| l.trim() == format!("interface: {}", iface)) {
        return Some(iface);
    }
    // 分流路由覆盖面：走该 utun 的每条路由按前缀长度算覆盖地址数，
    // 合计 >= 整个 IPv4 空间的 90% 才算真接管（排除 127/8 时约 99.6%，
    // 两条 /1 时 100%，只有一条 /1 时 50% 不算）。同 dest 去重防重复计数，
    // 前缀 >16 的细路由（如 198.20/16 本网段）不计，防凑数。
    let mut seen: Vec<&str> = Vec::new();
    let mut covered: u64 = 0;
    for line in netstat.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 4 { continue; }
        let dest = cols[0];
        // netstat 列尾可能带 Expire，Netif 不一定是最后一列：任一列等于 iface 即算
        if !cols.iter().any(|c| *c == iface) { continue; }
        if seen.contains(&dest) { continue; }
        // dest 格式：0/1、128.0/1、2/7、1（无斜杠=整段 /8 的缩写）
        let prefix: u32 = match dest.split_once('/') {
            Some((_, p)) => match p.parse() { Ok(v) => v, Err(_) => continue },
            None => {
                // 无斜杠只认纯数字段缩写（如 1、192.168.5），default 等不计
                if dest.chars().all(|c| c.is_ascii_digit() || c == '.') && dest.contains(|c: char| c.is_ascii_digit()) {
                    (dest.split('.').count() as u32) * 8
                } else { continue; }
            }
        };
        if prefix == 0 || prefix > 16 { continue; }
        seen.push(dest);
        covered += 1u64 << (32 - prefix);
    }
    if covered * 10 >= (1u64 << 32) * 9 { Some(iface) } else { None }
}
fn verify_tun_takeover(shared: &SharedState) -> Result<String, String> {
    let mut evidence = String::new();
    // P1-006：只验 IPv4 接管不够；state.ipv6 开启时 IPv6 也必须走同一个 utun（否则 AAAA 请求绕过 TUN 直连泄漏）。
    let want_v6 = lock_bg(&shared).state.get("ipv6").and_then(|v| v.as_bool()).unwrap_or(false);
    for _ in 0..25 {
        let (_, ifc) = run_cmd("/sbin/ifconfig", &[]);
        let (_, netstat) = run_cmd("/usr/sbin/netstat", &["-rn", "-f", "inet"]);
        // 查公网 IP 走哪个界面（只查路由表不发包）：分流路由生效时是 utun，
        // default 仍走 en1 是正常的，不能拿 default 判接管
        let (_, route) = run_cmd("/sbin/route", &["-n", "get", "8.8.8.8"]);
        if let Some(iface) = tun_takeover_iface(&ifc, &netstat, &route) {
            if !want_v6 { return Ok(iface); }
            let (_, ns6) = run_cmd("/usr/sbin/netstat", &["-rn", "-f", "inet6"]);
            let (_, rt6) = run_cmd("/sbin/route", &["-n", "get", "2001:4860:4860::8888"]);
            if tun_ipv6_routes_on_iface(&ns6, &rt6, &iface) {
                return Ok(format!("{} + IPv6", iface));
            }
            evidence = format!("IPv4 已由 {} 接管，但 IPv6 路由未走 {}；v6 路由：{}", iface, iface,
                ns6.lines().filter(|l| l.contains("utun") || l.starts_with("default")).take(8).collect::<Vec<_>>().join(" | "));
        } else {
            evidence = netstat.lines().filter(|l| l.contains("utun") || l.starts_with("default"))
                .take(12).collect::<Vec<_>>().join(" | ");
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    push_log(shared, &format!("level=error TUN 未验证到接管（无 198.20.0.1 的 utun，或走 utun 的分流路由覆盖不足 90%{}）；路由证据：{}",
        if want_v6 { "，或已开启 IPv6 但 IPv6 路由未走 utun" } else { "" }, evidence));
    Err("TUN 内核已启动但未接管数据包（虚拟网卡/分流路由未生效，详情看 core.log）".into())
}
fn start_core(shared: &SharedState) -> Result<String, String> {
    // 退出竞态（2026-12-24）：App 刚启动 setup 线程正在起内核时用户立刻 Cmd+Q，cleanup 先 stop 时
    // core_pid 还没记上，启动线程随后把内核拉起来就成孤儿。启动前/拿到 pid 后都要看 quitting，
    // 已在退出就立刻停掉刚起的进程，保证“退出=内核进程消失”。
    if shared.lock_runtime().quitting { return Err("正在退出，不启动内核".into()); }
    // 启动互斥：启动中时后来者等待；等待者应接手自己启动，不直接报“启动中”（run.starting 变 false 但内核没在跑时必须接手）。
    for i in 0..240 {
        {
            let mut sh = lock_bg(&shared);
            if sh.runtime.quitting { return Err("正在退出，不启动内核".into()); }
            if sh.runtime.run.claim_start() {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(500));
        if core_running(shared) { return Ok("内核已在运行".into()); }
        if i == 239 { return Err("内核正在启动中，请稍后再试".into()); }
    }
    // P0-003/P0-004：启动内核事务（失败时 start_core_inner 已回收本次子进程/助手进程，这里逐项核对并落记录）
    let mut tx = tx_begin(shared, "core-start");
    let r = start_core_inner(shared);
    // 代次在 finish/abort 里推进，旧进程迟到事件作废（RunState 单一事实源）
    let elevated = { let sh = lock_bg(&shared); sh.runtime.run.elevated && sh.runtime.core_pid > 0 };
    if r.is_ok() { shared.lock_runtime().run.finish_start(elevated); }
    else { shared.lock_runtime().run.abort_start(); }
    if r.is_ok() && shared.lock_runtime().quitting {
        stop_core(shared);
        let stopped = !core_running(shared);
        let msg = "正在退出，已停止刚启动的内核".to_string();
        tx.step("启动内核（退出竞态已回收）", false, &msg);
        tx.fail("启动内核", &msg, vec![TxStep { name: "停止刚启动的内核（退出竞态）".into(), ok: stopped,
            note: if stopped { "已确认内核退出".into() } else { "内核仍在运行，退出清理继续处理".into() } }], stopped);
        return Err(msg);
    }
    match &r {
        Ok(m) => { tx.step("启动内核并验证控制口/配置/TUN 接管", true, m); tx.commit(); }
        Err(e) => {
            tx.step("启动内核并验证控制口/配置/TUN 接管", false, e);
            // 启动失败补偿由 start_core_inner 内部完成：读线程创建失败杀子进程、退出竞态立即停、启动超时 stop_core；
            // 核对结果：内核若仍在运行，只应是「TUN 未接管/授权失败」时按常驻设计保留的可用内核（绝不再杀）。
            let running = core_running(shared);
            let gone = !running || lock_bg(shared).state.get("tun").and_then(|v| v.as_bool()).unwrap_or(false);
            let compensation = vec![TxStep {
                name: "核对启动失败后的进程/端口状态".into(), ok: true,
                note: if running { format!("内核仍在运行（{}），按设计保留：系统代理与其他功能不受影响", if gone { "TUN 未接管已回滚，内核常驻" } else { "授权失败/端口回收后旧内核保底" }) } else { "无残留进程".into() },
            }];
            tx.fail("启动内核", e, compensation, true);
        }
    }
    r
}
fn start_core_inner(shared: &SharedState) -> Result<String, String> {
    if shared.lock_runtime().quitting { return Err("正在退出，不启动内核".into()); }
    if core_running(shared) { return Ok("内核已在运行".into()); }
    // 起内核前先查端口：被占先回收自己的残留内核（关 TUN 后 root 内核异步退出、
    // App 重启后 pid 记录丢失的孤儿内核都在此列），回收成功继续启动；
    // 回收不掉才报冲突，不让测速把全节点误记 Timeout
    {
        let occupied = occupied_core_ports(shared);
        if !occupied.is_empty() && !reclaim_stale_core(shared, &occupied) {
            let msg = port_conflict_error(&occupied_core_ports(shared));
            push_log(shared, &format!("level=error {}", msg));
            return Err(msg);
        }
    }
    let dir = write_config(shared)?;
    let (tun, app) = { let sh = lock_bg(&shared); (sh.state.get("tun").and_then(|v| v.as_bool()).unwrap_or(false), sh.ui.app.clone()) };
    let bin = core_bin(&app);
    if !bin.exists() { return Err(format!("找不到 mihomo 内核文件：{}", bin.display())); }
    // 对标 CV lifecycle.rs startup_decision：Service Ready => 恒 Service，
    // 与 TUN 开关无关。助手已装就恒 root 常驻，TUN 开/关只热重载；
    // 普通内核开 TUN 才换 root 的旧写法每次都 stop/start，残留冲突全由此来。
    // 助手未装且 TUN 关：普通内核，不为装助手弹密码；TUN 开才 ensure 装一次。
    let helper_status = tun_helper_status();
    let mut use_elevated = cfg!(target_os = "macos") && (tun || helper_status.is_some());
    // TUN 关闭时若 v5 root 内核副本与应用内核不一致，不得悄悄继续运行旧 root 副本；
    // 此时使用当前应用目录中的普通用户内核。下次开启 TUN 时 ensure_tun_helper 会校验并升级 root 副本。
    if !tun {
        // 旧助手（v4 及更早）有子串认领/父目录未校验等洞：TUN 关时不再以 root 常驻，
        // 改用普通用户内核；下次开 TUN 时 ensure_tun_helper 升级到 v5（输一次管理员密码）。
        if let Some((v, _)) = helper_status.as_ref() {
            if *v < 5 {
                use_elevated = false;
                push_log(shared, "level=warning TUN 特权助手为旧版本，当前以普通内核启动；开启 TUN 时将升级助手（需输一次管理员密码）");
            }
        }
        if let Some((5, installed_hash)) = helper_status.as_ref() {
            let (hash_ok, hash_out) = run_cmd("/usr/bin/shasum", &["-a", "256", &bin.to_string_lossy()]);
            let current_hash = hash_out.split_whitespace().next().unwrap_or("");
            if !hash_ok || !installed_hash.eq_ignore_ascii_case(current_hash) {
                use_elevated = false;
                push_log(shared, "level=warning TUN 助手中的 root 内核副本与应用内核版本不一致；当前以应用目录中的普通内核启动，开启 TUN 前将自动校验并更新助手");
            }
        }
    }
    if use_elevated {
        let log = core_log_file();
        if let Some(d) = log.parent() { std::fs::create_dir_all(d).map_err(|e| format!("创建内核日志目录失败：{}", e))?; }
        if std::fs::symlink_metadata(&log).map(|m| m.file_type().is_symlink()).unwrap_or(false) {
            return Err("内核日志路径是符号链接，拒绝以管理员权限启动".into());
        }
        let mut log_options = std::fs::OpenOptions::new();
        log_options.create(true).append(true);
        #[cfg(unix)] { use std::os::unix::fs::OpenOptionsExt; log_options.mode(0o600).custom_flags(libc::O_NOFOLLOW | libc::O_CLOEXEC); }
        let log_file = log_options.open(&log).map_err(|e| format!("创建内核日志文件失败：{}", e))?;
        if !log_file.metadata().map_err(|e| e.to_string())?.is_file() { return Err("内核日志路径不是普通文件".into()); }
        drop(log_file);
        let q = |x: &Path| format!("'{}'", x.to_string_lossy().replace('\'', "'\\''"));
        // 不能用 nohup：osascript 的 do shell script 没有控制终端，macOS nohup 报
        // "can't detach from console: No such process" 后直接退出，内核根本没跑（真机 23:03 实证）。
        // 用 perl setsid 脱离会话再 exec，stdin 接 /dev/null，后台运行。
        // 优先特权助手免密启动（首次会弹一次密码装助手）；助手不可用才回退每次输密码
        // 只走特权助手免密启动；助手已装好后绝不回退 osascript 弹密码（用户要求一次都不要）
        if tun && !ensure_tun_helper(shared, &bin)? {
            return Err("TUN 特权助手不可用，未开启虚拟网卡（详情看 error.log）".into());
        }
        // 只认 v5 无参数协议：旧助手带路径参数的协议（调用方可传任意可执行文件/目录）已删除，
        // TUN 开时 ensure 已升级、TUN 关时上面已改普通内核；走到这里仍不是 v5 就拒绝，绝不猜测版本。
        let hv = tun_helper_version().ok_or("无法识别 TUN 特权助手版本，拒绝以不确定协议启动")?;
        if hv != 5 {
            return Err("TUN 特权助手为旧版本，开启 TUN 升级助手后再启动".into());
        }
        let (ok, out) = run_tun_helper(&["start"]);
        let pid: u32 = if ok { out.trim().parse().unwrap_or(0) } else { 0 };
        if pid == 0 {
            push_log(shared, "level=error TUN 特权助手启动失败，未回退输密码");
            return Err("TUN 特权助手启动失败，未开启虚拟网卡（详情看 error.log）".into());
        }
        if shared.lock_runtime().quitting {
            // 助手启动与退出清理竞态：清理可能已发过 stop，这里补一刀再退出，绝不留孤儿 root 内核
            let _ = run_tun_helper(&["stop"]);
            push_log(shared, "level=warning 内核启动期间收到退出，已立即停止刚启动的 root 内核");
            return Err("正在退出，已停止刚启动的内核".into());
        }
        let _ = q;
        {
            let mut sh = lock_bg(&shared);
            sh.runtime.core_pid = pid; sh.runtime.run.elevated = true; sh.runtime.core = None;
        }
        push_log(shared, &format!("内核已以管理员权限常驻启动 pid={}（TUN 开/关只热重载，不杀内核）", pid));
    } else {
        let mut child = Command::new(&bin).arg("-d").arg(&dir)
            .stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped())
            .spawn().map_err(|e| format!("内核启动失败：{}", e))?;
        let pid = child.id();
        for pipe in [child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>),
                     child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>)] {
            if let Some(pipe) = pipe {
                let shared2 = shared.clone();
                let reader = spawn_named("core-log-reader", move || {
                    // 空行不能 break（2026-12-23 扫描修复）：lines() 对空行返回 Ok("")，旧写法退出读取线程后
                    // 无人消费管道，mihomo 日志写满约 64KB 会阻塞卡死整个内核；只有读错误/EOF 才退出
                    for line in BufReader::new(pipe).lines() {
                        match line {
                            Ok(l) => { if !l.is_empty() { push_log(&shared2, &l); } }
                            Err(_) => break,
                        }
                    }
                });
                if let Err(e) = reader {
                    // P0-005：读线程起不来时无人消费管道，内核日志写满约 64KB 会卡死；直接判定启动失败并回收
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("内核日志读取线程创建失败，已停止本次启动的内核：{}", e));
                }
            }
        }
        if shared.lock_runtime().quitting {
            // 普通内核启动与退出竞态：立刻杀掉刚起的子进程，不留孤儿
            let _ = child.kill();
            let _ = child.wait();
            push_log(shared, "level=warning 内核启动期间收到退出，已立即停止刚启动的内核");
            return Err("正在退出，已停止刚启动的内核".into());
        }
        let mut sh = lock_bg(&shared);
        sh.runtime.core = Some(child); sh.runtime.core_pid = pid; sh.runtime.run.elevated = false;
    }
    for _ in 0..40 {
        if !core_running(shared) {
            // 内核进程刚起就退出（多半端口冲突/配置错）：立刻报真实失败，不等满 20 秒、不让测速误记 Timeout
            let msg = "内核进程启动后立即退出（多半端口冲突或配置错误，详情看 core.log），内核未启动".to_string();
            push_log(shared, &format!("level=error {}", msg));
            return Err(msg);
        }
        if core_api("GET", "/version", None).is_ok() {
            {
                let mut sh = lock_bg(&shared);
                if sh.runtime.core_started_at == 0 { sh.runtime.core_started_at = now_ms(); }
            }
            // 认领的残留 root 内核还跑着旧配置：热重载同步当前配置（新鲜启动重载同配置无害）
            if use_elevated {
                if let Err(e) = reload_config_tx(shared) {
                    push_log(shared, &format!("level=warning 内核启动后配置同步热重载失败：{}", e));
                }
            }
            apply_selection(shared);
            if tun && cfg!(target_os = "macos") {
                match verify_tun_takeover(shared) {
                    Ok(iface) => push_log(shared, &format!("TUN 已接管数据包：虚拟网卡 {} 已创建，分流路由走 {}", iface, iface)),
                    Err(e) => {
                        // 只回滚 TUN 配置，绝不杀内核、不动系统代理：内核常驻是系统代理/查 IP/测速的
                        // 依赖，起 TUN 失败把内核停掉会让已开的系统代理指向死端口、整机断网（用户反馈）。
                        {
                            let mut sh = lock_bg(&shared);
                            if let Some(o) = sh.state.as_object_mut() { o.insert("tun".into(), json!(false)); }
                            sh.runtime.run.tun = false;
                            persist_after_unlock(shared, sh, "background-or-best-effort state update");
                        }
                        if let Err(re) = reload_config_tx(shared) {
                            push_log(shared, &format!("level=warning TUN 回滚关闭配置热重载失败：{}", re));
                        }
                        push_log(shared, &format!("level=error TUN 启动失败（{}），已回滚 TUN 配置；内核常驻未杀、系统代理未动", e));
                        return Err(format!("{}（已回滚 TUN 配置，内核保持运行、系统代理未受影响）", e));
                    }
                }
            }
            return Ok("内核已启动".into());
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    // 启动超时清掉标记，否则永远回「已在运行」拉不起来
    stop_core(shared);
    Err("内核启动超时（20 秒控制口无响应），详情看 logs/core.log 与 error.log".into())
}
fn ensure_core(shared: &SharedState) -> Result<String, String> {
    if core_running(shared) { return Ok("内核已在运行".into()); }
    match start_core(shared) {
        Ok(m) => Ok(m),
        Err(e) => {
            // 自愈重试一次：瞬时失败再试；端口冲突/授权取消/内核文件缺失/TUN 未接管重试也没用，不重试
            // （TUN 未接管时内核其实已起来，重试会被“内核已在运行”当成成功，掩盖 TUN 失败）
            if e.contains("授权被取消") || e.contains("找不到 mihomo") || e.contains("未接管") || e.contains("TUN 特权助手") { return Err(e); }
            // 端口冲突也重试：残留内核异步退出，2 秒后再起多半已释放（回收已在 start 内做）
            if e.contains("端口冲突") { std::thread::sleep(Duration::from_millis(2000)); return start_core(shared); }
            push_log(shared, &format!("level=warning 内核启动失败，1 秒后自动重试一次：{}", e));
            std::thread::sleep(Duration::from_millis(1000));
            start_core(shared)
        }
    }
}
fn stop_core(shared: &SharedState) -> String {
    let (elevated, pid) = { let mut sh = lock_bg(&shared); sh.runtime.run.begin_stop(); (sh.runtime.run.elevated, sh.runtime.core_pid) };
    if elevated {
        // 特权助手免密停止（pid 记录丢失的孤儿 root 内核也靠助手 pidfile 停）；绝不回退弹密码
        let _ = pid;
        let (ok, _) = run_tun_helper(&["stop"]);
        // 等 root 内核真正退出、端口释放再清除 PID/模式；失败时保留运行态，避免 UI 假报停止。
        let stopped = ok && wait_ports_free(shared, 5);
        let mut sh = lock_bg(&shared);
        if stopped { sh.runtime.core = None; sh.runtime.core_pid = 0; sh.runtime.core_started_at = 0; sh.runtime.run.finish_stop(); }
        else { sh.runtime.run.abort_stop(); }
        if !stopped { push_log(shared, "level=error TUN 内核停止未能确认：助手失败或端口仍被占用，保留运行状态供后续恢复"); }
        return if stopped { "TUN 内核已停止".into() } else { "TUN 内核停止未确认：它可能仍在运行（详情看 error.log）".into() };
    }
    let child = { let mut sh = lock_bg(&shared); sh.runtime.run.stopping = true; sh.runtime.core.take() };
    match child {
        Some(mut child) => {
            let _ = child.kill();
            let start = Instant::now();
            let mut exited = false;
            loop {
                match child.try_wait() {
                    Ok(Some(_)) => { exited = true; break; }
                    Ok(None) if start.elapsed() <= Duration::from_millis(2500) => std::thread::sleep(Duration::from_millis(50)),
                    _ => break,
                }
            }
            if !exited {
                let _ = child.kill();
                exited = child.wait().map(|_| true).unwrap_or(false);
            }
            let mut sh = lock_bg(&shared);
            if exited { sh.runtime.core_pid = 0; sh.runtime.core_started_at = 0; sh.runtime.run.finish_stop(); "内核已停止".into() }
            else { sh.runtime.core = Some(child); sh.runtime.run.abort_stop(); "内核停止失败：进程尚未确认退出".into() }
        }
        None => {
            // 子进程句柄为空不等于内核不在：认领的残留内核、root 内核 elevated 标记丢失、
            // 旧实例拉起的内核都没有 Child 句柄。旧写法直接 finish_stop 返回，退出后内核残留。
            // 先请特权助手 stop（root 内核免密停，普通内核时助手无 pidfile 也无害），
            // 再按 core_pid 核对命令行确属本应用内核才 kill，最后等端口释放确认。
            let _ = run_tun_helper(&["stop"]);
            if pid > 0 {
                let (_, cmd) = run_cmd("/bin/ps", &["-p", &pid.to_string(), "-o", "command="]);
                if is_own_core_cmdline(&cmd) {
                    let _ = run_cmd("/bin/kill", &[&pid.to_string()]);
                }
            }
            let stopped = wait_ports_free(shared, 5);
            let mut sh = lock_bg(&shared);
            if stopped { sh.runtime.core_pid = 0; sh.runtime.core_started_at = 0; sh.runtime.run.finish_stop(); "内核已停止".into() }
            else { sh.runtime.run.abort_stop(); push_log(shared, "level=error 退出停内核未确认：端口仍被占用，内核可能残留"); "内核停止未确认：它可能仍在运行（详情看 error.log）".into() }
        }
    }
}
fn reload_core(shared: &SharedState) -> Result<(), String> {
    // 内核常驻（抄 Clash Verge）：配置变化只热重载，不杀内核。
    // 唯一例外：TUN 已开但当前是普通内核，必须换 root 内核一次（助手免密）。
    if !core_running(shared) {
        let (has, quitting) = { let sh = lock_bg(&shared); (!subs(&sh.state).is_empty(), sh.runtime.quitting) };
        if shared.lock_runtime().run.should_resident(has, quitting) {
            ensure_core(shared)?;
        }
        return Ok(());
    }
    let (tun_on, elevated) = { let sh = lock_bg(&shared); (sh.runtime.run.tun, sh.runtime.run.elevated) };
    if tun_on && !elevated && cfg!(target_os = "macos") {
        // 系统代理与 TUN/内核独立：换 root 内核同端口，OS 指向不用动、不重写
        stop_core(shared);
        ensure_core(shared)?;
        return Ok(());
    }
    reload_config_tx(shared)
}
// 启动恢复：若当前主用服务系统代理仍指向本软件端口（如强杀后残留/热重启），据此重建租约。
fn lease_from_current_active(shared: &SharedState) -> Option<ProxyLease> {
    let svc = active_service_name_fresh()?;
    let port = state_port(shared);
    let st = service_proxy_state_raw(&svc);
    let gen = shared.lock_runtime().run.generation;
    let lease = ProxyLease::from_state(svc, "127.0.0.1".into(), port as u16, gen, &st);
    if lease.any() { Some(lease) } else { None }
}
// 独立诊断：只读扫描全部网络服务，列出旧版本遗留的、指向本软件端口但不在当前租约里的代理项。
// 日常开关不走这里（日常只处理主用服务/租约服务）；用户确认后由 cleanup_proxy_leftovers 显式清理。
fn scan_proxy_leftovers(shared: &SharedState) -> Value {
    #[cfg(target_os = "macos")]
    {
        let port = state_port(shared);
        let lease_svc = shared.lock_runtime().proxy_lease.as_ref().map(|l| l.service.clone());
        let mut items = Vec::new();
        for svc in mac_services() {
            if lease_svc.as_deref() == Some(svc.as_str()) { continue; } // 当前租约服务由正常关闭流程处理
            let st = service_proxy_state_raw(&svc);
            let mut kinds: Vec<&str> = Vec::new();
            for (kind, label) in [("web", "Web"), ("secure", "HTTPS"), ("socks", "SOCKS")] {
                if kind_ours(&st, kind, port) { kinds.push(label); }
            }
            if !kinds.is_empty() { items.push(json!({"service": svc, "protocols": kinds})); }
        }
        return json!({"port": port, "leaseService": lease_svc, "items": items});
    }
    #[cfg(not(target_os = "macos"))]
    {
        json!({"port": state_port(shared), "leaseService": Value::Null, "items": []})
    }
}
fn cleanup_proxy_leftovers(shared: &SharedState, arg: &Value) -> Result<Value, String> {
    let list: Vec<String> = arg.get("services").and_then(|v| v.as_array()).or_else(|| arg.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.trim().to_string())).filter(|s| !s.is_empty()).collect())
        .unwrap_or_default();
    if list.is_empty() { return Err("未指定要清理的网络服务（先检测并向用户展示，再由用户确认清理）".into()); }
    #[cfg(target_os = "macos")]
    {
        let port = state_port(shared);
        let lease_svc = shared.lock_runtime().proxy_lease.as_ref().map(|l| l.service.clone());
        let active = active_service_name_fresh();
        let mut cleaned = Vec::new();
        for svc in list {
            // 只清明确指定、且不是当前租约/当前主用的服务（主用服务走正常开关，避免误关正在用的代理）
            if lease_svc.as_deref() == Some(svc.as_str()) || active.as_deref() == Some(svc.as_str()) { continue; }
            let st = service_proxy_state_raw(&svc);
            let mut done: Vec<&str> = Vec::new();
            for (kind, off_cmd, label) in [("web", "-setwebproxystate", "Web"), ("secure", "-setsecurewebproxystate", "HTTPS"), ("socks", "-setsocksfirewallproxystate", "SOCKS")] {
                if kind_ours(&st, kind, port) {
                    run_cmd("networksetup", &[off_cmd, &svc, "off"]);
                    done.push(label);
                }
            }
            if !done.is_empty() { cleaned.push(json!({"service": svc, "protocols": done})); }
        }
        if !cleaned.is_empty() { push_log(shared, &format!("已按用户确认清理旧版代理残留：{} 个服务", cleaned.len())); }
        return Ok(json!({"cleaned": cleaned}));
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err("此平台不支持系统代理残留清理".into())
    }
}
// 端口/内核配置变化后仅按当前主用服务重新应用系统代理并同步 Active 状态。
fn reapply_system_proxy(shared: &SharedState) -> Result<(), String> {
    match set_system_proxy(shared, true) {
        Ok(_) => {
            let svc = shared.lock_runtime().proxy_lease.as_ref().map(|l| l.service.clone());
            let mut sh = lock_bg(&shared);
            sh.runtime.run.mark_proxy_active(svc);
            sh.ui.proxy_cache = None;
            Ok(())
        }
        Err(e) => {
            let msg = format!("系统代理未跟随新设置更新：{}", e);
            let yielded = e.contains("正被其他代理软件占用") || e.contains("其他代理软件的 TUN");
            {
                let mut sh = lock_bg(&shared);
                if yielded { sh.runtime.run.mark_proxy_yielded(msg.clone()); } else { sh.runtime.run.mark_proxy_failed(msg.clone()); }
                sh.ui.proxy_cache = None;
            }
            set_terminal_env(shared, false);
            push_log(shared, &format!("level=error {}", msg));
            Err(msg)
        }
    }
}
fn stop_system_proxy_only(shared: &SharedState) -> String {
    let _busy = proxy_busy_guard(shared);
    // P0-003/P0-004：关闭系统代理事务（补偿为释放租约 + 清终端注入并回读确认）
    let mut tx = tx_begin(shared, "close-proxy");
    let mut msgs: Vec<String> = Vec::new();
    {
        let mut sh = lock_bg(&shared);
        sh.ui.proxy_cache = None; // 强制重读
        sh.runtime.run.mark_proxy_off(); // 用户主动关闭：状态机 Off，意愿由状态机推导
    }
    // 只释放本软件租约记录的服务/协议并还原接管前原值（死端口只关闭）；不扫描全部服务、
    // 不清理其他网卡旧遗留，已被其他软件改写的项一律不碰。
    // 系统代理关闭就关闭终端注入（无条件，不看 TUN）：清本软件注入并还原接管前终端行。
    let mut close_error: Option<String> = None;
    match set_system_proxy(shared, false) {
        Ok(m) => {
            tx.step("释放本软件系统代理租约并回读确认", true, &m);
            if !m.is_empty() { msgs.push(m); }
        }
        Err(e) => {
            let msg = format!("关系统代理失败：{}", e);
            tx.step("释放本软件系统代理租约并回读确认", false, &msg);
            close_error = Some(msg.clone());
            push_log(shared, &format!("level=error {}", msg));
            { let mut sh = lock_bg(&shared); sh.runtime.run.mark_proxy_failed(msg.clone()); sh.ui.proxy_cache = None; }
            msgs.push(msg);
        }
    }
    let env_note = set_terminal_env(shared, false);
    let env_ok = !env_note.contains("失败");
    tx.step("清理终端代理注入并还原接管前终端设置", env_ok, &env_note);
    if !env_ok { push_log(shared, &format!("level=error 关系统代理后清理终端注入失败：{}", env_note)); }
    msgs.push(env_note);
    // 内核常驻：关系统代理不杀内核（抄 Clash Verge），只撤系统代理指向；
    // 内核留着热重载/测速/节点页都即时可用，退出软件或删光订阅才停。
    if core_running(shared) { msgs.push("内核常驻未停".into()); }
    match close_error {
        Some(e) => {
            // 补偿验证：租约确实还在就保持 rollback_incomplete，启动恢复/手动重试继续释放
            let lease_left = shared.lock_runtime().proxy_lease.is_some();
            let compensation = vec![TxStep {
                name: "确认本软件系统代理租约已释放".into(), ok: !lease_left,
                note: if lease_left { "租约仍在，启动恢复将继续释放".into() } else { String::new() },
            }];
            tx.fail("释放本软件系统代理租约", &e, compensation, !lease_left);
        }
        None => tx.commit(),
    }
    msgs.into_iter().filter(|m| !m.is_empty()).collect::<Vec<_>>().join("；")
}
fn require_subscription(shared: &SharedState, action: &str) -> Result<(), String> {
    let ok = { let sh = lock_bg(&shared); subs(&sh.state).iter().any(|x| x.get("raw").is_some()) };
    if ok { return Ok(()); }
    let msg = format!("没有订阅，不能{}：先到「订阅」页导入 Clash YAML 订阅链接（V2 数据目录 {} 独立于 V1）", action, data_dir().display());
    push_log(shared, &format!("level=error {}", msg));
    Err(msg)
}
fn current_node_name() -> Option<String> {
    let p = core_api("GET", "/proxies", None).ok()?;
    let mut cur = p.get("proxies")?.get("PROXY")?.get("now")?.as_str()?.to_string();
    for _ in 0..5 {
        match p.get("proxies")?.get(&cur).and_then(|g| g.get("now")).and_then(|v| v.as_str()) {
            Some(n) if n != cur => cur = n.to_string(),
            _ => break,
        }
    }
    Some(cur)
}
fn verify_current_node_or_switch(shared: &SharedState) -> Result<(), String> {
    // 真流量验证，不只看 gstatic 测速：真机 2026-12-22 当前节点美国硅谷
    // https 测速 167ms「真通」，但真实 dial（ip-api/ipinfo/apple/chatgpt）
    // 全 context deadline exceeded，接管后全机没网、查 IP 全 502。
    // 用 ip-check 专用入口真查一次出口 IP（强制走 PROXY），查到才算通；
    // 不通就换测速活的节点并真查复核，最多试 3 个候选。
    // 经系统代理同一个 mixed 端口按当前模式（规则/全局/直连）查出口 IP：
    // 规则/全局走所选节点，直连模式直连（此时没网与节点无关，不该因死节点拦着开代理）
    let ip_port = state_port(shared) as u16;
    let mut tried: Vec<String> = Vec::new();
    for attempt in 0..4 {
        let cur = current_node_name().unwrap_or_default();
        if !cur.is_empty() && !tried.contains(&cur) {
            tried.push(cur.clone());
            match query_proxy_ip_once(ip_port) {
                Ok(info) => {
                    push_log(shared, &format!("接管前验证：当前节点 {} 真流量查到出口 IP {}，真通",
                        cur, info.get("ip").and_then(|v| v.as_str()).unwrap_or("")));
                    return Ok(());
                }
                Err(e) => push_log(shared, &format!("level=warning 接管前验证：当前节点 {} 真流量不通（{}），换活节点再验", cur, e)),
            }
        }
        if attempt == 3 { break; }
        if quota_blocked_recent(shared) {
            push_log(shared, "level=warning 节点返回 403（流量可能已用尽或订阅已到期），停止自动换节点");
            break;
        }
        // P1-004：手动选择的节点不能被自动逻辑静默覆盖——真流量不通只提示，不自动换节点改写 state
        let manual = lock_bg(shared).state.get("selectionSource").and_then(|v| v.as_str()) == Some("manual");
        if manual {
            push_log(shared, "level=warning 当前为手动选择节点，真流量不通也不自动切换；请手动测速后换节点或关闭系统代理");
            break;
        }
        // 换一个没试过的测速活节点（pick 内部已落盘选择）
        let exclude = tried.last().cloned().unwrap_or_default();
        match pick_fastest_alive_excluding(shared, &exclude) {
            Some((name, delay)) if !tried.contains(&name) => {
                push_log(shared, &format!("接管前已换到候选节点 {}（测速 {}ms），真流量复核", name, delay));
            }
            Some((name, _)) => { push_log(shared, &format!("level=warning 候选节点 {} 已试过且不通", name)); break; }
            None => break,
        }
    }
    if quota_blocked_recent(shared) {
        return Err("订阅流量可能已用尽或已到期（节点返回 403），请到订阅站查看剩余流量/续费".into());
    }
    Err("当前节点真流量不通且无可用节点可切换".into())
}
fn start_all(shared: &SharedState, force: bool) -> Result<String, String> {
    require_subscription(shared, "打开系统代理")?;
    let _ = force;
    // 只有用户手动点击开启才进入 Starting（Yielded 不会自动恢复）；先清缓存与旧提示。
    {
        let mut sh = lock_bg(&shared);
        sh.runtime.run.begin_proxy_start();
        sh.ui.proxy_cache = None;
    }
    if active_service_name_fresh().is_none() {
        let msg = "系统代理未打开：无法识别当前主用网络服务，未修改任何系统代理设置".to_string();
        { let mut sh = lock_bg(&shared); sh.runtime.run.mark_proxy_failed(msg.clone()); }
        push_log(shared, &format!("level=warning 打开系统代理已拒绝：{}", msg));
        return Err(msg);
    }
    // 2026-12-24/25 互斥：V2 与 Clash Verge 等其他代理软件不能同时打开。对方活着占用主用服务系统代理
    // （如 127.0.0.1:7897 在监听）或它的 TUN 正在接管流量时，本软件直接拒绝打开并保持原样（不改任何代理设置、
    // 不弹确认框、不抢端口、不杀内核）；状态置 Yielded 等用户手动再试。只有对方残留的失效死端口才允许直接覆盖。
    if let Some(other) = foreign_occupancy(shared) {
        let msg = format!("系统代理未打开：{}。本软件与它互斥、不能同时打开，本次未改动任何系统代理设置；请先关闭对方的系统代理/TUN（或退出该软件）后再试", other);
        { let mut sh = lock_bg(&shared); sh.runtime.run.mark_proxy_yielded(msg.clone()); }
        push_log(shared, &format!("level=warning 打开系统代理已拒绝：{}", msg));
        return Err(msg);
    }
    let _busy = proxy_busy_guard(shared);
    // P0-003/P0-004：开启系统代理事务（成功提交、失败逆序补偿并逐项验证，中断/补偿不完整留待启动恢复）
    let mut tx = tx_begin(shared, "open-proxy");
    let result = (|| -> Result<String, String> {
        let a = ensure_core(shared)?;
        tx.step("确认内核运行并预热控制器", true, &a);
        // 接管前先验当前节点真通（走 mixed 端口按当前模式查出口 IP）：不通就换活节点；
        // 无活节点直接失败，系统代理还没写，原设置原样保留，绝不接管后全机没网（2026-12-22）。
        // 点一次立即生效：先写系统代理并回读确认，真流量验证异步做（旧写法同步等三站
        // 出口 IP、最长 8 秒×多轮，开关像没反应还要再点）。对方占用已在上面拒绝，
        // 不会从 Clash Verge 手里抢；节点不通时异步验证会自动换活节点并记日志。
        let b = set_system_proxy(shared, true)?;
        tx.step("写入系统代理（已回读确认，真流量验证异步进行）", true, &b);
        let shared2 = shared.clone();
        let _ = spawn_named("proxy-verify-after-open", move || {
            if let Err(e) = verify_current_node_or_switch(&shared2) {
                // 系统代理此时已写入并回读确认，异步验证失败只提示“已开启但链路不通”，不能再报旧文案「未接管系统代理」
                push_log(&shared2, &format!("level=error 系统代理已开启但真流量验证失败：{}（开关保持开启，可手动换节点或关闭）", e));
            }
        });
        let c = set_terminal_env(shared, true);
        tx.step("写入终端代理注入", true, &c);
        Ok(format!("{}；{}；{}", a, b, c))
    })();
    match result {
        Ok(msg) => {
            let svc = {
                let sh = lock_bg(&shared);
                sh.runtime.proxy_lease.as_ref().map(|l| l.service.clone()).or_else(|| sh.runtime.run.active_service.clone())
            };
            { let mut sh = lock_bg(&shared); sh.runtime.run.mark_proxy_active(svc); sh.ui.proxy_cache = None; }
            tx.step("系统代理状态置 Active（租约已记录）", true, "");
            tx.commit();
            Ok(msg)
        }
        Err(e) => {
            // 打开失败已回滚系统代理设置：只释放本软件租约（若有）；set_system_proxy(true) 失败时其内部已回滚
            // 本次写入，绝不碰其他服务/软件；terminal 环境变量同步清除，内核常驻不杀。
            let lease_exists = shared.lock_runtime().proxy_lease.is_some();
            if lease_exists { let _ = set_system_proxy(shared, false); }
            let env_note = set_terminal_env(shared, false);
            let lease_left = shared.lock_runtime().proxy_lease.is_some();
            let compensation_ok = !lease_left;
            let compensation = vec![
                TxStep { name: "释放本软件系统代理租约并回读确认".into(), ok: !lease_left,
                    note: if lease_left { "租约仍存在，启动恢复将继续释放".into() }
                          else if lease_exists { "已关闭，回读无本软件指向".into() }
                          else { "未持有租约，无需关闭".into() } },
                TxStep { name: "清理终端代理注入".into(), ok: true, note: tx_note(&env_note) },
            ];
            let failed_step = if e.contains("当前节点真流量不通") { "接管前验证当前节点真流量" }
                else if e.contains("内核") { "确认内核运行并预热控制器" }
                else if e.contains("系统代理") || e.contains("主用") { "写入系统代理并回读验证" }
                else { "打开系统代理" };
            let msg = if e.starts_with("系统代理未打开：") { e } else { format!("打开系统代理失败：{}", e) };
            let yielded = msg.contains("正被其他代理软件占用") || msg.contains("其他代理软件的 TUN");
            {
                let mut sh = lock_bg(&shared);
                if yielded { sh.runtime.run.mark_proxy_yielded(msg.clone()); } else { sh.runtime.run.mark_proxy_failed(msg.clone()); }
                sh.ui.proxy_cache = None;
            }
            // 内核常驻不杀：系统代理已回滚，流量不进内核，留着下次直接用
            push_log(shared, &format!("level=error {}", msg));
            tx.fail(failed_step, &msg, compensation, compensation_ok);
            Err(msg)
        }
    }
}

fn monitor_tun_learn(shared: &SharedState, conns: &[Value], flush: bool) -> usize {
    let mut changed = false;
    let mut learned = 0usize;
    {
        let mut sh = lock_bg(&shared);
        if sh.state.get("tun").and_then(|v| v.as_bool()) != Some(true) { return 0; }
        if sh.state.get("mode").and_then(|v| v.as_str()) != Some("rule") { return 0; }
        let skip = ["Google Chrome","Chromium","Safari","Firefox","Microsoft Edge","mihomo","代理上网","畅行","ChangXing","ClashData","VueMiMo","VueClashMimo","VueClashMimoV1","VueClashMimoV2","Electron","Clash","WeChat","微信","QQ","DingTalk","钉钉","Feishu","飞书","kernel_task","launchd","mdnsresponder"];
        let mut forced = sh.state.get("forcedProxyApps").and_then(|v| v.as_array()).cloned().unwrap_or_default();
        let mut custom: Vec<Value> = sh.state.get("customRules").and_then(|v| v.as_array()).cloned().unwrap_or_default();
        for c in conns {
            let host = c.get("metadata").and_then(|m| m.get("host")).and_then(|v| v.as_str()).unwrap_or("").to_lowercase().trim_end_matches('.').to_string();
            let process = c.get("metadata").and_then(|m| m.get("process")).and_then(|v| v.as_str()).unwrap_or("")
                .rsplit('/').next().unwrap_or("").to_string();
            if host.is_empty() || process.is_empty() || skip.contains(&process.as_str()) || is_domestic_host(&host) { continue; }
            if host.split('.').count() == 4 && host.split('.').all(|p| p.parse::<u8>().is_ok()) { continue; }
            if host == "localhost" || host.ends_with(".local") { continue; }
            let learn_app = ["whatsapp","gemini","google","anthropic","claude","openai","chatgpt"].iter().any(|k| process.to_lowercase().contains(k));
            let chains: Vec<String> = c.get("chains").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
            if !learn_app && !chains.contains(&"DIRECT".to_string()) { continue; }
            if forced.len() >= 500 || custom.len() >= 1000 { continue; }
            if !forced.iter().any(|x| x.get("process").and_then(|v| v.as_str()) == Some(process.as_str())
                && x.get("host").and_then(|v| v.as_str()) == Some(host.as_str())) {
                forced.push(json!({"process": process, "host": host, "at": chrono::Utc::now().to_rfc3339()}));
                changed = true; learned += 1;
            }
            if !custom.iter().any(|x| x.as_str() == Some(host.as_str())) {
                custom.push(json!(host)); changed = true;
            }
        }
        if changed {
            if let Some(o) = sh.state.as_object_mut() {
                o.insert("forcedProxyApps".into(), Value::Array(forced));
                o.insert("customRules".into(), Value::Array(custom));
            }
            // flush=关 TUN 前最后一波：只落盘，配置由恢复系统代理时重启内核统一写入生效
            sh.runtime.tun_learn_deadline = if flush { 0 } else { now_ms() + 3000 }; // 防抖 3 秒攒一批再重载
            persist_after_unlock(shared, sh, "background-or-best-effort state update");
        }
    }
    if changed { push_log(shared, &format!("TUN 学习到 {} 条新 App 域名，已记入持久规则（关 TUN 后保留）", learned)); }
    learned
}
// root 常驻内核 stdout 由特权助手直写 core.log，push_log 看不到 mihomo 的
// dial 超时行，maybe_switch_on_timeout 以前对 root 内核是死代码（真机
// 2026-12-22 12:02-12:06 几十条 dial PROXY 超时一次没换节点）。
// 轮询尾随文件新增行，只认 mihomo 格式（time="..."）喂给切换判定，不重复写日志。
fn tail_core_log_for_dial_timeout(shared: &SharedState) {
    use std::io::Seek;
    let f = core_log_file();
    let len = match std::fs::metadata(&f) { Ok(m) => m.len(), Err(_) => return };
    let offset = {
        let mut sh = lock_bg(&shared);
        if sh.runtime.core_log_offset == u64::MAX { sh.runtime.core_log_offset = len; return; } // 首次只记位置，不拿旧日志触发
        if len < sh.runtime.core_log_offset { sh.runtime.core_log_offset = 0; } // 日志轮转/清空后从头
        sh.runtime.core_log_offset
    };
    if len <= offset { return; }
    // P0-007：单次最多读 512KB，避免日志短时暴涨（debug 级别/内核刷屏）造成瞬时内存尖峰；剩余下一轮再读
    let end = len.min(offset.saturating_add(512 * 1024));
    let mut fh = match std::fs::File::open(&f) { Ok(x) => x, Err(_) => return };
    if fh.seek(std::io::SeekFrom::Start(offset)).is_err() { return; }
    let mut buf = Vec::new();
    if std::io::Read::take(&mut fh, end - offset).read_to_end(&mut buf).is_err() { return; }
    // 只处理到最后一个完整行，半行留到下轮
    let complete = buf.iter().rposition(|b| *b == b'\n').map(|i| i + 1).unwrap_or(0);
    if complete == 0 { return; }
    { shared.lock_runtime().core_log_offset = offset + complete as u64; }
    let text = String::from_utf8_lossy(&buf[..complete]).to_string();
    for line in text.lines() {
        if line.starts_with("time=\"") {
            let level = if line.contains("level=error") { "error" } else { "warning" };
            maybe_switch_on_timeout(shared, line, level);
        }
    }
}
fn same_core_pid_after_ensure(pid_before: u32, pid_after: u32) -> bool {
    pid_before != 0 && pid_before == pid_after
}
fn polling_loop(shared: SharedState) {
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let quitting = shared.lock_runtime().quitting;
        if quitting { break; }
        // P0-007：root 内核直写 core.log 不经过 push_log，只能由轮询检查大小；error.log 也在 root 外单独设上限
        // 持 LOG_WRITE_LOCK 轮转，避免与 append_log_line 的整行写入并发截断撕裂日志
        rotate_log_safe(&core_log_file(), LOG_MAX_BYTES);
        rotate_log_safe(&error_log_file(), LOG_MAX_BYTES);
        tail_core_log_for_dial_timeout(&shared);
        // TUN 学习防抖到期重载
        let learn_due = {
            let mut sh = lock_bg(&shared);
            if sh.runtime.tun_learn_deadline > 0 && now_ms() >= sh.runtime.tun_learn_deadline { sh.runtime.tun_learn_deadline = 0; true } else { false }
        };
        if learn_due && core_running(&shared) {
            if reload_config_tx(&shared).is_ok() {
                push_log(&shared, "TUN 学到的规则已生效并持久保存（关 TUN 后只开系统代理也走代理）");
            }
        }
        if !core_running(&shared) {
            // 内核常驻：意外退出自动拉起（有订阅、非退出中）
            let (has_sub, quitting, next_at) = { let sh = lock_bg(&shared); (!subs(&sh.state).is_empty(), sh.runtime.quitting, sh.runtime.restart_next_at) };
            // 内核常驻裁决只看 RunState：有订阅非退出就拉起，不因关代理/TUN 停
            if shared.lock_runtime().run.should_resident(has_sub, quitting) {
                // 失败退避（2026-12-23 扫描修复）：持续失败时旧写法每秒 build_config/写配置/-t 校验/sudo 风暴
                // 瞬时失败 2→4→8…上限 60 秒；永久失败（找不到内核/配置校验/端口被占/助手不可用）5 分钟再试一次
                let now = now_ms();
                if now < next_at { continue; }
                let pid_before = shared.lock_runtime().core_pid;
                match ensure_core(&shared) {
                    // 其他流程（启动线程/用户点打开上网）正在或已经拉起内核：start_core 等锁后看到已在运行直接返回。
                    // 这次轮询并没有重启内核，不能谎报「内核已自动重启」（真机 2026-12-29 00:26:25.789 启动 root 内核后
                    // 0.2s 就出现「内核已自动重启」，实际是轮询调用撞上启动线程的竞态）。
                    Ok(m) if m == "内核已在运行" => {
                        { let mut sh = lock_bg(&shared); sh.runtime.restart_fails = 0; sh.runtime.restart_next_at = 0; }
                        push_log(&shared, "内核已由其他启动流程拉起，确认运行中");
                    }
                    Ok(_) => {
                        { let mut sh = lock_bg(&shared); sh.runtime.restart_fails = 0; sh.runtime.restart_next_at = 0; }
                        let pid_after = shared.lock_runtime().core_pid;
                        if same_core_pid_after_ensure(pid_before, pid_after) {
                            // ensure_core 成功但 pid 未变：启动线程已拉起同一内核，这次不是重启（2026-12-30 真机
                            // 20:16:42.332 记录 pid=37135 后 0.14s 又误报「自动拉起/自动重启」）
                            push_log(&shared, "内核已由其他启动流程拉起，确认运行中");
                        } else {
                            push_log(&shared, "内核不在（常驻模式），自动拉起内核");
                            push_log(&shared, "内核已自动重启");
                        }
                    }
                    Err(e) => {
                        let mut sh = lock_bg(&shared);
                        sh.runtime.restart_fails = sh.runtime.restart_fails.saturating_add(1);
                        let permanent = e.contains("授权被取消") || e.contains("找不到 mihomo") || e.contains("端口冲突")
                            || e.contains("配置校验没通过") || e.contains("TUN 特权助手") || e.contains("未接管");
                        let backoff_ms = if permanent { 300_000 } else { (1000i64 << sh.runtime.restart_fails.min(6)).min(60_000) };
                        sh.runtime.restart_next_at = now_ms() + backoff_ms;
                        if !sh.ui.poll_fail_logged {
                            sh.ui.poll_fail_logged = true;
                            let (n, wait_s) = (sh.runtime.restart_fails, backoff_ms / 1000);
                            drop(sh);
                            push_log(&shared, &format!("level=error 内核自动重启失败（连续第 {} 次，{} 秒后再试）：{}", n, wait_s, e));
                        }
                    }
                }
            }
            continue;
        }
        match core_api("GET", "/connections", None) {
            Ok(c) => {
                let now = now_ms();
                let down_total = c.get("downloadTotal").and_then(|v| v.as_u64()).unwrap_or(0);
                let up_total = c.get("uploadTotal").and_then(|v| v.as_u64()).unwrap_or(0);
                let conns = c.get("connections").and_then(|v| v.as_array()).cloned().unwrap_or_default();
                let payload = {
                    let mut sh = lock_bg(&shared);
                    let (pu, pd, pt) = sh.stats.last_totals;
                    if pt > 0 {
                        let dt = ((now - pt) as f64 / 1000.0).max(0.001);
                        sh.stats.speed = json!({
                            "down": (down_total.saturating_sub(pd) as f64 / dt),
                            "up": (up_total.saturating_sub(pu) as f64 / dt),
                            "downTotal": down_total, "upTotal": up_total, "connections": conns.len()});
                    }
                    sh.stats.last_totals = (up_total, down_total, now);
                    record_traffic_sample(&mut sh, down_total);
                    let snap = traffic_snapshot(&mut sh);
                    if let (Some(sp), Some(sn)) = (sh.stats.speed.as_object_mut(), snap.as_object()) {
                        for (k, v) in sn { sp.insert(k.clone(), v.clone()); }
                    }
                    sh.ui.poll_fail_logged = false;
                    sh.stats.speed.clone()
                };
                monitor_tun_learn(&shared, &conns, false);
                if let Some(app) = shared.lock_ui().app.clone() {
                    let _ = app.emit("traffic", payload.clone());
                }
            }
            Err(e) => {
                let mut sh = lock_bg(&shared);
                if !sh.ui.poll_fail_logged {
                    sh.ui.poll_fail_logged = true; drop(sh);
                    push_log(&shared, &format!("level=warning 流量轮询失败（内核接口没响应，恢复后自动继续）：{}", e));
                }
            }
        }
    }
}
fn watchdog_loop(shared: SharedState) {
    // 2026-12-25 规范：看门狗只做检测、让出与 UI 状态同步，绝不自动恢复/抢占系统代理。
    // 每 5 秒一轮，只强制读当前主用服务（识别失败返回空数组，不扫描其他服务）：
    //   1) 检测到其他代理软件占用（主用服务指向活着的外部端口，或对方 TUN 在接管流量）：
    //      若本软件在管理（Active/有租约/开了 TUN）→ 状态置 Yielded：看门狗严格只读，绝不写 Wi-Fi 系统代理配置
    //      （不调用 set_system_proxy/networksetup 写命令、不抢不清理，对方 7897 与我方旧项都保持原样，租约留待用户手动处理）；
    //      仅清终端环境变量、关闭本软件 TUN（热重载不杀内核），不杀内核、不改对方设置；已 Yielded 则保持、不重复清理；
    //   2) 外部代理释放后：只标记 externalReleased 供 UI 提示，保持 Yielded，绝不自动开启；
    //      只有用户手动点击 start_all 才重新检查并尝试接管；
    //   3) 系统代理被外部直接关闭（无其他软件占用）：同步关闭为 Off、清理本软件租约/终端环境，不抢回。
    let mut last_traffic = 0i64;
    loop {
        std::thread::sleep(Duration::from_secs(5));
        let (quitting, port) = {
            let sh = lock_bg(&shared);
            (sh.runtime.quitting, sh.state.get("port").and_then(|v| v.as_u64()).unwrap_or(MIXED_PORT as u64))
        };
        if quitting { break; }
        // 流量整点/午夜结算（内核没跑也结算、开机补算），5 秒一次即可
        let now = now_ms();
        if now - last_traffic >= 5000 {
            last_traffic = now;
            { let mut sh = lock_bg(&shared); load_traffic(&mut sh); finalize_traffic(&mut sh); save_traffic(&mut sh, false); }
        }
        if shared.lock_runtime().proxy_busy > 0 { continue; } // 正在切换端口/写系统代理/TUN，别把半途状态当成外部接管
        let states = active_proxy_state_fresh();
        let active_known = states.as_array().map(|a| a.iter().any(|s| s.get("active").and_then(|v| v.as_bool()) == Some(true))).unwrap_or(false);
        let owner = proxy_owner(&states, port);
        let live = other_live_proxies(&states, port);
        let ftun = foreign_tun_takeover_system();
        let occupied = !live.is_empty() || ftun.is_some();
        let (pstate, lease_exists, tun_on) = {
            let sh = lock_bg(&shared);
            (sh.runtime.run.proxy_state, sh.runtime.proxy_lease.is_some(),
             sh.state.get("tun").and_then(|v| v.as_bool()).unwrap_or(false))
        };
        if occupied {
            if pstate == ProxyState::Yielded {
                // 已经让出：只保证 UI 标记为未释放，不清理不抢不自动开
                let mut sh = lock_bg(&shared);
                if sh.runtime.run.proxy_external_released { sh.runtime.run.proxy_external_released = false; }
                sh.ui.proxy_cache = None;
                continue;
            }
            if pstate == ProxyState::Active || lease_exists || tun_on {
                let what = match (live.is_empty(), ftun.as_deref()) {
                    (false, Some(u)) => format!("系统代理 {}，TUN {}", live.join("、"), u),
                    (false, None) => format!("系统代理 {}", live.join("、")),
                    (true, Some(u)) => format!("TUN {}", u),
                    _ => String::new(),
                };
                // 2026-12-25 最新口径：看门狗严格只读，绝不写 Wi-Fi 系统代理配置（不调用 set_system_proxy/networksetup 写命令）。
                // 对方正在使用代理/监听端口时，本软件只更新状态主动让出；租约保留，由用户手动关闭/开启时再按“当前仍指向本软件才处理”清理。
                set_terminal_env(&shared, false);
                // 关闭本软件 TUN：按现有安全流程改配置+热重载；不杀内核、不改系统代理
                if tun_on {
                    {
                        let mut sh = lock_bg(&shared);
                        if let Some(o) = sh.state.as_object_mut() { o.insert("tun".into(), json!(false)); }
                        sh.runtime.run.tun = false;
                        persist_after_unlock(&shared, sh, "background-or-best-effort state update");
                    }
                    if core_running(&shared) { let _ = reload_config_tx(&shared); }
                }
                {
                    let mut sh = lock_bg(&shared);
                    sh.runtime.run.mark_proxy_yielded(what.clone());
                    sh.ui.proxy_cache = None;
                }
                push_log(&shared, &format!("检测到其他代理软件占用（{}），本软件互斥让出：看门狗只读不动系统代理配置、不抢不清理，仅清终端环境、TUN 同步关闭，不杀内核，等待用户手动开启", what));
            }
            continue;
        }
        // 外部代理已释放：只更新 UI 标记，保持 Yielded，绝不自动恢复
        if pstate == ProxyState::Yielded {
            let newly = { let mut sh = lock_bg(&shared); let was = sh.runtime.run.proxy_external_released; sh.runtime.run.mark_external_released(); !was };
            { shared.lock_ui().proxy_cache = None; }
            if newly {
                push_log(&shared, "外部代理已释放，本软件保持已让出、不自动恢复；请手动点击「系统代理」开启");
            }
            continue;
        }
        if !active_known { continue; } // 主用服务识别失败：不做判断、不抢、不改状态
        // 系统代理被外部直接关闭/清空（无其他代理软件占用）：看门狗只同步本地状态为 Off，绝不写系统代理配置，不抢回、不杀内核
        if pstate == ProxyState::Active && owner != ProxyOwner::Ours {
            set_terminal_env(&shared, false);
            {
                let mut sh = lock_bg(&shared);
                sh.runtime.run.mark_proxy_off();
                sh.runtime.proxy_lease = None; // 只作废内部租约记录，不调用任何 networksetup 写操作
                sh.ui.proxy_cache = None;
            }
            push_log(&shared, "系统代理已不再由本软件接管（已被外部关闭或仅剩失效死端口），已同步为关闭、不抢回、不改系统代理配置（内核常驻不杀）");
        }
    }
}

