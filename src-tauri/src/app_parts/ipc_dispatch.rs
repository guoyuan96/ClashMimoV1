// ---- 桥接分发：通道名/参数/返回与 Electron 版 IPC 一致 ----
fn arg_str(arg: &Value) -> String { crate::ipc::string_arg(arg) } // 类型化参数解析集中在 ipc.rs
/// 写命令事务锁（2026-12-27 开关独立修复）：系统代理与 TUN 各一把锁，可同时操作、
/// 互不等待；同开关重复点击排队执行（不拒绝、不回滚）。其他写命令与开关互斥，
/// 避免设置/订阅改配置时与开关交叉。读命令不取锁。
static MUTATE_RW_LOCK: std::sync::RwLock<()> = std::sync::RwLock::new(());
static PROXY_SWITCH_LOCK: Mutex<()> = Mutex::new(());
static TUN_SWITCH_LOCK: Mutex<()> = Mutex::new(());
fn is_mutating_channel(channel: &str) -> bool {
    !matches!(channel,
        "state" | "logs" | "proxies" | "rules-info" | "network-info" | "wifi-info" | "proxy-leftovers"
        | "client-error" | "version" | "traffic-log-size" | "read-traffic-log" | "get-global-extend"
        | "get-kernel-config" | "get-sub-url" | "get-sub-profile" | "node-detail" | "read-clipboard"
        | "copy-text" | "open-log-dir" | "hide-window" | "delay" | "speedtest" | "proxy-info"
        | "tx-status" | "diagnostics" | "link-diag" | "node-health" | "helper-integrity" | "global-script-status"
        | "connections")
}
#[allow(dead_code)] // 字段只为持有锁 guard 到操作结束，不读取
enum MutateRwGuard {
    Read(std::sync::RwLockReadGuard<'static, ()>),
    Write(std::sync::RwLockWriteGuard<'static, ()>),
}
struct MutateOpGuard {
    _rw: Option<MutateRwGuard>,
    _switch: Option<std::sync::MutexGuard<'static, ()>>,
}
impl MutateOpGuard {
    fn acquire(channel: &str) -> Result<Self, String> {
        if channel == "toggle" || channel == "toggle-force" {
            let switch = PROXY_SWITCH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let rw = MUTATE_RW_LOCK.read().unwrap_or_else(|e| e.into_inner());
            return Ok(Self { _rw: Some(MutateRwGuard::Read(rw)), _switch: Some(switch) });
        }
        if channel == "tun" {
            let switch = TUN_SWITCH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
            let rw = MUTATE_RW_LOCK.read().unwrap_or_else(|e| e.into_inner());
            return Ok(Self { _rw: Some(MutateRwGuard::Read(rw)), _switch: Some(switch) });
        }
        if is_mutating_channel(channel) {
            let rw = MUTATE_RW_LOCK.try_write().map_err(|_| {
                "另一个写操作正在进行中，请等它完成后再试（本次操作未执行、未提交）".to_string()
            })?;
            return Ok(Self { _rw: Some(MutateRwGuard::Write(rw)), _switch: None });
        }
        Ok(Self { _rw: None, _switch: None })
    }
}
fn is_switch_channel(channel: &str) -> bool { matches!(channel, "toggle" | "toggle-force" | "tun") }
fn dispatch(shared: &SharedState, channel: &str, arg: &Value) -> Result<Value, String> {
    if !crate::ipc::known_channel(channel) {
        return Err(format!("未知接口：{}（INVALID_ARG）", channel));
    }
    // P0-001：写命令串行（在读取 previous_state 之前取锁，持到回滚结束后释放）
    let _mutate_guard = MutateOpGuard::acquire(channel)?;
    // IPC 命令级状态事务：任何分支返回错误且已改变持久状态时，统一恢复原快照。
    // 分支自身若已完成补偿，状态相同，不会重复回滚。
    // 开关有自己的补偿回滚，不做全局 previous_state 回滚：两开关并行时，
    // 一个失败绝不能把另一个刚成功的状态一起还原。
    let previous_state = if is_switch_channel(channel) { Value::Null }
        else { shared.lock().map_err(|_| "状态锁已中毒".to_string())?.state.clone() };
    let result = (|| -> Result<Value, String> {
    match channel {
        "client-error" => {
            // 界面错误（invoke 失败/未捕获异常）回传后端，落 error.log + 日志页；截断防刷屏
            let text = if let Some(t) = arg.as_str() { t.to_string() }
                else { arg.get("message").and_then(|v| v.as_str()).unwrap_or("").to_string() };
            let text: String = text.chars().take(2000).collect();
            if !text.trim().is_empty() { push_log(shared, &format!("level=error 界面错误：{}", text)); }
            Ok(json!({"ok": true, "errorLog": error_log_file().to_string_lossy()}))
        }
        "network-info" => Ok(network_info(shared, arg.as_bool().unwrap_or(false))),
        "wifi-info" => Ok(network_info(shared, arg.as_bool().unwrap_or(false)).get("wifi").cloned().unwrap_or(json!({}))),
        "proxy-leftovers" => Ok(scan_proxy_leftovers(shared)),
        "cleanup-proxy-leftovers" => cleanup_proxy_leftovers(shared, arg),
        "state" => {
            // 普通 UI 状态查询：只看当前主用服务（允许 5 秒缓存；关键开关操作会强制刷新）
            let states = system_proxy_states(shared);
            let port = state_port(shared);
            let system_on = proxy_is_ours(&states, port);
            let owner = proxy_owner(&states, port);
            let active_now = active_service_name();
            let running = core_running(shared);
            // P0-001：Shared 锁内只取内存快照，不在持锁时深拷贝订阅 raw / 拼装响应；拼装与 JSON 构造在锁外完成
            let (mut out, sanitized_subs, sanitized_cur, run_snap, core_started_at, speed, snap) = {
                let mut sh = shared.lock().map_err(|_| "状态锁已中毒，拒绝读取不可信运行状态".to_string())?;
                let mut o = Map::new();
                if let Some(src) = sh.state.as_object() {
                    for (k, v) in src {
                        // subscriptions/subscription 单独做脱敏（丢弃 raw、URL），不把原始大字段克隆出来
                        // globalMerge/globalScript/kernelConfigOverride 原文不进 state 响应
                        // （打包界面编辑走 get-global-extend/get-kernel-config 专用通道）
                        if !matches!(k.as_str(), "subscriptions" | "subscription" | "globalMerge" | "globalScript" | "kernelConfigOverride") {
                            o.insert(k.clone(), v.clone());
                        }
                    }
                }
                let subs_san: Vec<Value> = sh.state.get("subscriptions").and_then(|v| v.as_array())
                    .map(|a| { let h = sh.state.get("subAutoUpdateHours").and_then(|v| v.as_u64()).unwrap_or(24);
                        a.iter().map(|s| sanitize_sub_with(s, h)).collect() }).unwrap_or_default();
                let cur_san = current_sub(&sh.state).map(|s| sanitize_sub_with(&s, sh.state.get("subAutoUpdateHours").and_then(|v| v.as_u64()).unwrap_or(24))).unwrap_or(Value::Null);
                let run_snap = sh.runtime.run.snapshot_with(running, system_on);
                let core_started_at = sh.runtime.core_started_at;
                let speed = sh.stats.speed.clone();
                let snap = traffic_snapshot(&mut sh);
                (o, subs_san, cur_san, run_snap, core_started_at, speed, snap)
            };
            out.insert("subscriptions".into(), Value::Array(sanitized_subs));
            out.insert("subscription".into(), sanitized_cur);
            // 裁决出口：running/systemProxyOn/tun 只认 RunState verdict，不再用观测值与
            // state.json 副本各拼一份（tun 持久化副本与 run.tun 不一致时以 run.tun 为准）
            let eff_proxy = run_snap.get("effectiveProxy").and_then(|v| v.as_bool()).unwrap_or(system_on);
            if let Some(t) = run_snap.get("tun").cloned() { out.insert("tun".into(), t); }
            out.insert("running".into(), json!(eff_proxy));
            out.insert("systemProxyOn".into(), json!(eff_proxy));
            out.insert("systemProxyOwner".into(), json!(match &owner {
                ProxyOwner::Ours => "ours", ProxyOwner::Off => "off", ProxyOwner::Other(_) => "other", ProxyOwner::Unknown => "unknown" }));
            out.insert("systemProxyOther".into(), json!(match &owner { ProxyOwner::Other(d) => d.clone(), _ => String::new() }));
            out.insert("activeServiceNow".into(), json!(active_now));
            out.insert("coreRunning".into(), json!(running));
            out.insert("runState".into(), run_snap);
            out.insert("coreStartedAt".into(), json!(core_started_at));
            out.insert("speed".into(), speed);
            out.insert("traffic".into(), snap);
            out.insert("paths".into(), json!({"dataDir": data_dir().to_string_lossy(),
              "stateFile": state_file().to_string_lossy(), "configFile": config_file().to_string_lossy(),
              "trafficLog": traffic_log_file().to_string_lossy(),
              "coreLog": core_log_file().to_string_lossy(),
              "errorLog": error_log_file().to_string_lossy()}));
            Ok(Value::Object(out))
        }
        "import-sub" => {
            let (url, name_in) = if let Some(s) = arg.as_str() { (s.to_string(), String::new()) }
                else { (arg.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                        arg.get("name").and_then(|v| v.as_str()).unwrap_or("").trim().to_string()) };
            let url = url.trim().to_string();
            if !url.to_ascii_lowercase().starts_with("https://") {
                return Err("链接不对，要以 https:// 开头（http 明文订阅链接含 token 会被窃听，已拒绝）".into());
            }
            let _inflight = SubDownloadGuard::acquire(&url, "该订阅链接的下载/导入")?;
            let data = download_sub(&url)?;
            let count = data.get("count").and_then(|v| v.as_u64()).unwrap_or(0);
            let previous_state = { let sh = lock_bg(&shared); sh.state.clone() };
            let mut tx = tx_begin(shared, "sub-update");
            let msg = {
                let mut sh = lock_bg(&shared);
                let mut list = subs(&sh.state);
                if let Some(exist) = list.iter_mut().find(|s| s.get("url").and_then(|v| v.as_str()) == Some(url.as_str())) {
                    if let (Some(eo), Some(do_)) = (exist.as_object_mut(), data.as_object()) {
                        for (k, v) in do_ { eo.insert(k.clone(), v.clone()); }
                        if !name_in.is_empty() && !RESERVED.contains(&name_in.as_str()) {
                            eo.insert("name".into(), json!(name_in));
                        }
                    }
                    let name = exist.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    if let Some(o) = sh.state.as_object_mut() { o.insert("subscriptions".into(), Value::Array(list)); }
                    commit_state_guard(shared, sh)?;
                    format!("订阅「{}」已更新，{} 个节点", name, count)
                } else {
                    let mut name = if name_in.is_empty() { format!("订阅{}", list.len() + 1) } else { name_in };
                    if RESERVED.contains(&name.as_str()) { name.push_str("订阅"); }
                    while list.iter().any(|s| s.get("name").and_then(|v| v.as_str()) == Some(name.as_str())) { name.push('·'); }
                    let mut item = data.as_object().cloned().unwrap_or_default();
                    item.insert("id".into(), json!(format!("sub-{}", now_ms())));
                    item.insert("name".into(), json!(name.clone()));
                    item.insert("url".into(), json!(url));
                    let id = item.get("id").cloned();
                    list.push(Value::Object(item));
                    let total = list.len();
                    if let Some(o) = sh.state.as_object_mut() {
                        o.insert("subscriptions".into(), Value::Array(list));
                        if o.get("currentSubId").map(|v| v.is_null()).unwrap_or(true) {
                            o.insert("currentSubId".into(), id.unwrap_or(Value::Null));
                        }
                    }
                    commit_state_guard(shared, sh)?;
                    format!("已添加订阅「{}」，{} 个节点（共 {} 条订阅）", name, count, total)
                }
            };
            tx_commit_and_reload(shared, &mut tx, &previous_state, "热重载内核应用导入的订阅")?;
            recompute_quota_state_from_state(shared);
            Ok(json!({"count": count, "msg": msg}))
        }
        "switch-sub" => {
            let id = arg_str(arg);
            let name = {
                let sh = lock_bg(&shared);
                subs(&sh.state).into_iter().find(|x| x.get("id").and_then(|v| v.as_str()) == Some(id.as_str()))
                    .and_then(|s| s.get("name").and_then(|v| v.as_str()).map(|v| v.to_string()))
                    .ok_or("订阅不存在")?
            };
            let previous_state = { let sh = lock_bg(&shared); sh.state.clone() };
            let mut tx = tx_begin(shared, "sub-update");
            {
                let mut sh = lock_bg(&shared);
                if let Some(o) = sh.state.as_object_mut() { o.insert("currentSubId".into(), json!(id)); }
                commit_state_guard(shared, sh)?;
            }
            tx.step("提交当前订阅到状态文件", true, "");
            if core_running(shared) {
                if let Err(e) = core_api("PUT", "/proxies/PROXY", Some(&json!({"name": name}))) {
                    let msg = format!("切换订阅失败：内核里没有「{}」分组（节点可能全不支持），先刷新订阅。{}", name, e);
                    tx.step("切换内核 PROXY 分组到所选订阅", false, &e);
                    tx_fail_and_rollback(shared, &mut tx, &previous_state, "切换内核 PROXY 分组到所选订阅", &msg, true);
                    return Err(msg);
                }
                tx.step("切换内核 PROXY 分组到所选订阅", true, "");
            } else {
                tx.step("内核未运行，当前订阅在启动后生效", true, "");
            }
            tx.commit();
            recompute_quota_state_from_state(shared);
            Ok(Value::Null)
        }
        "refresh-sub" => {
            let id = arg_str(arg);
            let (url, name) = {
                let sh = lock_bg(&shared);
                let s = subs(&sh.state).into_iter().find(|x| x.get("id").and_then(|v| v.as_str()) == Some(id.as_str()))
                    .ok_or("订阅不存在")?;
                (s.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                 s.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string())
            };
            let _inflight = SubDownloadGuard::acquire(&url, "该订阅的刷新")?;
            let data = download_sub(&url)?;
            let count = data.get("count").and_then(|v| v.as_u64()).unwrap_or(0);
            let _ = name;
            let previous_state = { let sh = lock_bg(&shared); sh.state.clone() };
            let mut tx = tx_begin(shared, "sub-update");
            let current_name = {
                let mut sh = lock_bg(&shared);
                let mut list = subs(&sh.state);
                // P1-003：下载期间订阅可能被删除/改名：找不到就报错不写盘，不再把旧列表原样保存后谎报“已刷新”
                let Some(s) = list.iter_mut().find(|x| x.get("id").and_then(|v| v.as_str()) == Some(id.as_str())) else {
                    return Err("订阅在刷新期间已被删除，本次下载结果未保存".into());
                };
                if let (Some(so), Some(do_)) = (s.as_object_mut(), data.as_object()) {
                    for (k, v) in do_ { so.insert(k.clone(), v.clone()); }
                }
                let current_name = s.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                if let Some(o) = sh.state.as_object_mut() { o.insert("subscriptions".into(), Value::Array(list)); }
                commit_state_guard(shared, sh)?;
                current_name
            };
            tx_commit_and_reload(shared, &mut tx, &previous_state, "热重载内核应用刷新后的订阅")?;
            recompute_quota_state_from_state(shared);
            let quota_tail = {
                let sh = lock_bg(&shared);
                let cur = sh.state.get("currentSubId").and_then(|v| v.as_str()).unwrap_or("");
                subs(&sh.state).into_iter().find(|s| s.get("id").and_then(|v| v.as_str()) == Some(cur))
                    .or_else(|| subs(&sh.state).into_iter().next())
                    .filter(|s| s.get("quotaExhausted").and_then(|v| v.as_bool()).unwrap_or(false))
                    .and_then(|s| s.get("quotaNotice").and_then(|v| v.as_str()).map(|n| format!("；{}", n)))
                    .unwrap_or_default()
            };
            Ok(json!(format!("订阅「{}」已刷新，{} 个节点{}", current_name, count, quota_tail)))
        }
        "delete-sub" => {
            let id = arg_str(arg);
            let previous_state = { let sh = lock_bg(&shared); sh.state.clone() };
            let mut tx = tx_begin(shared, "sub-update");
            let (name, remaining) = {
                let mut sh = lock_bg(&shared);
                let list = subs(&sh.state);
                let s = list.iter().find(|x| x.get("id").and_then(|v| v.as_str()) == Some(id.as_str()))
                    .ok_or("订阅不存在")?.clone();
                let name = s.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let list: Vec<Value> = list.into_iter().filter(|x| x.get("id").and_then(|v| v.as_str()) != Some(id.as_str())).collect();
                let remaining = list.len();
                if let Some(o) = sh.state.as_object_mut() {
                    o.insert("subscriptions".into(), Value::Array(list.clone()));
                    if o.get("currentSubId").and_then(|v| v.as_str()) == Some(id.as_str()) {
                        o.insert("currentSubId".into(), list.first().and_then(|x| x.get("id")).cloned().unwrap_or(Value::Null));
                    }
                }
                commit_state_guard(shared, sh)?;
                (name, remaining)
            };
            // 内核打开软件就常驻、退出才停：删光订阅只热重载空配置，不杀内核、不动两开关
            tx_commit_and_reload(shared, &mut tx, &previous_state, "热重载内核应用删除订阅后的配置")?;
            recompute_quota_state_from_state(shared);
            Ok(json!(format!("订阅「{}」已删除，还剩 {} 条", name, remaining)))
        }
        "toggle" => {
            let on = crate::ipc::bool_arg(arg).ok_or("toggle 参数必须是布尔值")?;
            Ok(json!(if on { start_all(shared, false)? } else { stop_system_proxy_only(shared) }))
        },
        "toggle-force" => Ok(json!(start_all(shared, true)?)),
        "tun" => {
            let on = crate::ipc::bool_arg(arg).ok_or("TUN 参数必须是布尔值")?;
            push_log(shared, &format!("TUN 开关请求：{}", if on { "开启" } else { "关闭" }));
            if on {
                let has_sub = { let sh = lock_bg(&shared); !subs(&sh.state).is_empty() };
                if !shared.lock_runtime().run.tun_available(has_sub) { require_subscription(shared, "开启 TUN")?; }
            }
            let cur = lock_bg(&shared).state.get("tun").and_then(|v| v.as_bool()).unwrap_or(false);
            if on == cur && core_running(shared) {
                if cur { return Ok(json!("TUN 模式已开启")); }
                // TUN 已关也核对终端注入残留：系统代理未开启就清注入，不残留本软件端口
                let note = clear_terminal_env_unless_proxy_active(shared, "关 TUN 核对终端注入");
                return Ok(json!(format!("TUN 模式已关闭；{}", note)));
            }
            // 2026-12-24/25 互斥：V2 与 Clash Verge 等不能同时打开。对方正占用系统代理（活端口）或对方 TUN
            // 正在接管流量时，拒绝开启 TUN，不改状态、不热重载、不抢；关 TUN 永远允许（让出）。
            if on {
                if active_service_name_fresh().is_none() {
                    let msg = "TUN 未开启：无法识别当前主用网络服务，未改动 TUN 与系统代理设置".to_string();
                    push_log(shared, &format!("level=warning 开启 TUN 已拒绝：{}", msg));
                    return Err(msg);
                }
                if let Some(other) = foreign_occupancy(shared) {
                    let msg = format!("TUN 未开启：{}。本软件与它互斥、不能同时打开，本次未改动 TUN 与系统代理设置；请先关闭对方的系统代理/TUN（或退出该软件）后再试", other);
                    push_log(shared, &format!("level=warning 开启 TUN 已拒绝：{}", msg));
                    return Err(msg);
                }
            }
            let _busy = proxy_busy_guard(shared);
            // 关 TUN 前先把最后一波连接学完（轮询 1 秒一次，不等下一轮就关会漏掉刚访问的域名）
            if !on && cur && core_running(shared) {
                match core_api("GET", "/connections", None) {
                    Ok(c) => { let conns = c.get("connections").and_then(|v| v.as_array()).cloned().unwrap_or_default();
                               monitor_tun_learn(shared, &conns, true); }
                    Err(e) => push_log(shared, &format!("level=warning 关 TUN 前最后学习失败（已学到的规则不受影响）：{}", e)),
                }
            }
            // 开 TUN 先确认特权助手可用，再开事务、再记意愿：助手未装时先弹一次管理员密码安装，
            // 取消/失败直接报错，state.tun 保持 false、普通内核不重载，绝不让普通内核
            // 拿 tun.enable=true 的配置误开虚拟网卡（真机 operation not permitted）。
            // 事务必须在助手确认之后再开：旧写法先 tx_begin 再 ensure_tun_helper，用户点取消直接 `?` 返回，
            // TxRun::Drop 会留下一条 aborted 的 tun-toggle 记录，下次启动“恢复未完成事务”平白多一条噪声。
            // 助手装好后以后零密码，root 内核常驻，开/关只热重载。
            if on && cfg!(target_os = "macos") {
                let elevated = { let sh = lock_bg(&shared); sh.runtime.run.tun_hot_reload_only(sh.runtime.core_pid) };
                if !elevated {
                    let bin = core_bin(&shared.lock_ui().app.clone());
                    if !ensure_tun_helper(shared, &bin)? {
                        return Err("TUN 特权助手不可用，未开启虚拟网卡（当前内核与系统代理未受影响）".into());
                    }
                }
            }
            // P0-003/P0-004：TUN 开关事务（失败按逆序补偿并验证 utun/分流路由，中断留待启动恢复）
            let mut tx = tx_begin(shared, "tun-toggle");
            // 记下意愿：配置生成的 tun.enable 以此为准。内核没跑时由 ensure_core 按此配置直接拉起。
            { let mut sh = lock_bg(&shared);
              if let Some(o) = sh.state.as_object_mut() { o.insert("tun".into(), json!(on)); }
              sh.runtime.run.tun = on;
              commit_state_guard(shared, sh)?; }
            // TUN 与系统代理独立：只有 TUN 改配置。内核常驻（root 由特权助手启动）时只热重载
            // （同 Clash Verge toggle_tun_mode 只 patch enable_tun_mode），永不杀内核、不动系统代理。
            // 普通内核（未装助手）要开 TUN 才换一次 root 内核；关 TUN 不需要。
            let result: Result<String, String> = (|| {
                if on {
                    let was_running = core_running(shared);
                    let elevated = { let sh = lock_bg(&shared); sh.runtime.run.tun_hot_reload_only(sh.runtime.core_pid) };
                    if was_running && !elevated { stop_core(shared); }
                    if !core_running(shared) {
                        // 打开软件就常驻：这里只是没跑时按新配置拉起。start_core_inner 内含 TUN 接管验证，
                        // 验证失败只会回滚 TUN 配置并返回错误，内核保持运行、系统代理不受影响。
                        ensure_core(shared)?;
                    } else {
                        // root 内核常驻：写新配置（tun.enable 已改）+ 热重载，内核/端口/系统代理都不动
                        reload_config_tx(shared)?;
                        let iface = verify_tun_takeover(shared)?;
                        push_log(shared, &format!("TUN 已接管数据包：虚拟网卡 {} 已创建，分流路由走 {}（热重载，内核未重启）", iface, iface));
                    }
                    // 若走 ensure_core 且启动路径验证失败，会把 state.tun 回滚为 false；以实际状态为准
                    let now_tun = lock_bg(&shared).state.get("tun").and_then(|v| v.as_bool()).unwrap_or(false);
                    if !now_tun {
                        return Err("TUN 内核已启动但未接管数据包（虚拟网卡/分流路由未生效，详情看 core.log）；已回滚 TUN，内核与系统代理保持可用".into());
                    }
                    return Ok("TUN 已开启（临时接管，期间学到的 App 规则会持久保存）".to_string());
                }
                // 关 TUN：内核常驻只热重载 tun.enable=false，永不杀内核、系统代理开关原样不动
                if !core_running(shared) { return Ok("TUN 模式已关闭".to_string()); }
                reload_config_tx(shared)?;
                // 必须确认 mihomo 真把 utun 与分流路由撤掉，不能热重载完就假报成功
                let mut removed = false;
                for _ in 0..30 {
                    let (_, ifc) = run_cmd("/sbin/ifconfig", &[]);
                    let (_, ns) = run_cmd("/usr/sbin/netstat", &["-rn", "-f", "inet"]);
                    let (_, rt) = run_cmd("/sbin/route", &["-n", "get", "8.8.8.8"]);
                    let (_, ns6) = run_cmd("/usr/sbin/netstat", &["-rn", "-f", "inet6"]);
                    let (_, rt6) = run_cmd("/sbin/route", &["-n", "get", "2001:4860:4860::8888"]);
                    let v4_still = tun_takeover_iface(&ifc, &ns, &rt).is_some();
                    let v6_still = own_tun_iface(&ifc).map(|iface| tun_ipv6_routes_on_iface(&ns6, &rt6, &iface)).unwrap_or(false);
                    if !v4_still && !v6_still { removed = true; break; }
                    std::thread::sleep(Duration::from_millis(100));
                }
                if !removed {
                    return Err("TUN 已热重载关闭但虚拟网卡/分流路由 3 秒内未撤掉（详情看 core.log）".into());
                }
                let learned = lock_bg(&shared).state.get("forcedProxyApps").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
                push_log(shared, &format!("TUN 已关闭（热重载，内核常驻未杀，系统代理继续可用；已保留 {} 条学到的 App 规则）", learned));
                Ok(format!("TUN 已关闭，学到的 {} 条 App 规则已保留并生效，系统代理未动", learned))
            })();
            if let Err(e) = result.as_ref() {
                tx.step(if on { "开启 TUN 并验证虚拟网卡/分流路由接管" } else { "关闭 TUN 并确认虚拟网卡/分流路由撤销" }, false, e);
            }
            if let Err(e) = result {
                // 只回滚 TUN 开关本身：开失败 => 确保关；关失败 => 恢复开。内核常驻、系统代理绝不动。
                // 补偿动作按逆序执行并逐项验证（先恢复旧配置，再验证状态/分流路由与期望一致）。
                let rollback_to = if on { false } else { true };
                let (compensation, compensation_ok) = {
                    let mut steps: Vec<(&'static str, Box<dyn FnOnce() -> Result<(), String> + '_>)> = Vec::new();
                    steps.push(("回滚 TUN 开关状态并落盘", Box::new(move || {
                        let mut sh = lock_bg(&shared);
                        if let Some(o) = sh.state.as_object_mut() { o.insert("tun".into(), json!(rollback_to)); }
                        sh.runtime.run.tun = rollback_to;
                        commit_state_guard(&shared, sh)
                    })));
                    steps.push(("热重载恢复旧 TUN 配置", Box::new(move || {
                        if core_running(&shared) { reload_config_tx(&shared) } else { Ok(()) }
                    })));
                    steps.push(("验证补偿结果与回滚后的 TUN 意愿一致", Box::new(move || {
                        let want = lock_bg(&shared).state.get("tun").and_then(|v| v.as_bool()).unwrap_or(false);
                        if want != rollback_to { return Err("state.tun 未回滚到期望值".into()); }
                        if !want && core_running(&shared) && tun_runtime_taken_over().is_some() {
                            return Err("TUN 开关已回滚为关，但虚拟网卡/分流路由仍残留".into());
                        }
                        Ok(())
                    })));
                    run_tx_compensation(steps)
                };
                push_log(shared, &format!("level=error TUN {}失败（已回滚 TUN 开关，内核常驻未杀、系统代理未动）：{}", if on { "开启" } else { "关闭" }, e));
                tx.fail(if on { "开启 TUN 并验证虚拟网卡/分流路由接管" } else { "关闭 TUN 并确认虚拟网卡/分流路由撤销" }, &e, compensation, compensation_ok);
                return Err(format!("{}（内核保持运行、系统代理未受影响）", e));
            }
            let mut message = result.unwrap_or_default();
            tx.step(if on { "开启 TUN 并验证虚拟网卡/分流路由接管" } else { "关闭 TUN 并确认虚拟网卡/分流路由撤销" }, true, &message);
            if !on {
                // 关 TUN 清终端注入（系统代理仍开启时保留正在用的注入，见助手注释）
                let note = clear_terminal_env_unless_proxy_active(shared, "关 TUN 清理终端注入");
                tx.step("关 TUN 后清理终端代理注入", !note.contains("失败"), &note);
                message = format!("{}；{}", message, note);
            }
            tx.commit();
            Ok(json!(message))
        }
        "mode" => {
            let mode = arg_str(arg);
            if !["rule", "global", "direct"].contains(&mode.as_str()) { return Err(format!("模式不对：{}", mode)); }
            let previous_state = { let sh = lock_bg(&shared); sh.state.clone() };
            let mut tx = tx_begin(shared, "mode");
            { let mut sh = lock_bg(&shared);
              if let Some(o) = sh.state.as_object_mut() { o.insert("mode".into(), json!(mode)); }
              commit_state_guard(shared, sh)?; }
            tx.step("提交代理模式到状态文件", true, "");
            if core_running(shared) {
                // 全局模式必须先把 GLOBAL 指到 PROXY；旧写法 let _ = 忽略失败，会导致“改了模式但流量没走代理”假成功
                if mode == "global" {
                    if let Err(e) = core_api("PUT", "/proxies/GLOBAL", Some(&json!({"name": "PROXY"}))) {
                        tx.step("切换 GLOBAL 到 PROXY", false, &e);
                        tx_fail_and_rollback(shared, &mut tx, &previous_state, "切换 GLOBAL 到 PROXY", &e, true);
                        return Err(e);
                    }
                    tx.step("切换 GLOBAL 到 PROXY", true, "");
                }
                if let Err(e) = core_api("PATCH", "/configs", Some(&json!({"mode": mode}))) {
                    tx.step("切换内核代理模式", false, &e);
                    tx_fail_and_rollback(shared, &mut tx, &previous_state, "切换内核代理模式", &e, true);
                    return Err(e);
                }
                tx.step("切换内核代理模式", true, "");
                apply_selection(shared); // 全局=GLOBAL→PROXY→所选节点；规则/直连同样保留所选
                tx.step("应用当前节点选择", true, "");
            } else {
                tx.step("内核未运行，模式在启动后生效", true, "");
            }
            tx.commit();
            Ok(json!(format!("模式：{}", match mode.as_str() { "rule" => "规则", "global" => "全局（全部走代理）", _ => "直连" })))
        }
        "proxies" => {
            if core_running(shared) {
                match core_api("GET", "/proxies", None) {
                    // 回包必须真有 proxies 对象才用；解析失败变 {raw} 时绝不能把空表给界面
                    // （订阅有 39 个节点、节点页却提示没订阅），记 error.log 并回静态节点兜底。
                    Ok(p) if p.get("proxies").and_then(|v| v.as_object()).map(|o| !o.is_empty()).unwrap_or(false) => return Ok(p),
                    Ok(_) => push_log(shared, "level=error 内核 /proxies 回包解析失败（无 proxies 对象），已回静态节点兜底，节点不会空"),
                    Err(e) => push_log(shared, &format!("level=error 内核 /proxies 读取失败（{}），已回静态节点兜底", e)),
                }
            }
            // P0-001：先取状态快照、释放锁，再做 YAML 解析/静态节点表构造（大订阅时很慢，不能占着 Shared 锁）
            let snapshot = { let sh = lock_bg(&shared); sh.state.clone() };
            Ok(static_proxies(&snapshot))
        }
        "select-proxy" => {
            let group = arg.get("group").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let name = arg.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let previous_state = { let sh = lock_bg(&shared); sh.state.clone() };
            let mut tx = tx_begin(shared, "select-proxy");
            {
                let mut sh = lock_bg(&shared);
                let list = subs(&sh.state);
                if let Some(o) = sh.state.as_object_mut() {
                    if group == "PROXY" {
                        o.insert("selectedGroup".into(), json!(name));
                        if let Some(s) = list.iter().find(|x| x.get("name").and_then(|v| v.as_str()) == Some(name.as_str())) {
                            o.insert("currentSubId".into(), s.get("id").cloned().unwrap_or(Value::Null));
                        }
                    } else if list.iter().any(|x| x.get("name").and_then(|v| v.as_str()) == Some(group.as_str())) {
                        o.insert("selectedGroup".into(), json!(group));
                        o.insert("selectedNode".into(), json!(name));
                        if let Some(s) = list.iter().find(|x| x.get("name").and_then(|v| v.as_str()) == Some(group.as_str())) {
                            o.insert("currentSubId".into(), s.get("id").cloned().unwrap_or(Value::Null));
                        }
                    } else if ["全球智能", "香港智能", "AI专用"].contains(&group.as_str()) {
                        // 智能分组内切节点也要落盘：热重载后按此恢复，否则重置回池里第一个节点、查 IP 跟着变
                        o.insert("selectedGroup".into(), json!(group));
                        o.insert("selectedNode".into(), json!(name));
                    }
                }
                commit_state_guard(shared, sh)?;
            }
            tx.step("提交分组选择到状态文件", true, "");
            if core_running(shared) {
                let to_sub_group = group != "PROXY" && subs(&lock_bg(&shared).state).iter().any(|x| x.get("name").and_then(|v| v.as_str()) == Some(group.as_str()));
                if to_sub_group {
                    // 选订阅分组时 PROXY 必须同步指过去；忽略失败会让后面切 group 成功但流量仍走旧分组
                    if let Err(e) = core_api("PUT", "/proxies/PROXY", Some(&json!({"name": group}))) {
                        tx.step("切换 PROXY 到订阅分组", false, &e);
                        tx_fail_and_rollback(shared, &mut tx, &previous_state, "切换 PROXY 到订阅分组", &e, true);
                        return Err(e);
                    }
                    tx.step("切换 PROXY 到订阅分组", true, "");
                }
                if let Err(e) = core_api("PUT", &format!("/proxies/{}", url_encode(&group)), Some(&json!({"name": name}))) {
                    tx.step("切换内核策略组节点", false, &e);
                    tx_fail_and_rollback(shared, &mut tx, &previous_state, "切换内核策略组节点", &e, true);
                    return Err(e);
                }
                tx.step("切换内核策略组节点", true, "");
            } else {
                tx.step("内核未运行，选择在启动后生效", true, "");
            }
            tx.commit();
            Ok(Value::Null)
        }
        "delay" => {
            // 内核未起/端口冲突：直接报真实错误并写 error.log，绝不返回一表 0 把全部节点记成 Timeout 藏掉
            if let Err(e) = ensure_core(shared) {
                let msg = format!("测速失败，内核没起来（{}）；未记 Timeout，节点不会隐藏", e);
                push_log(shared, &format!("level=error {}", msg));
                return Err(msg);
            }
            if let Err(e) = core_api("GET", "/version", None) {
                let msg = format!("测速失败，内核接口无响应（{}）；未记 Timeout，节点不会隐藏", e);
                push_log(shared, &format!("level=error {}", msg));
                return Err(msg);
            }
            let group = arg_str(arg);
            let p = match core_api("GET", "/proxies", None) {
                Ok(v) => v,
                Err(e) => {
                    let msg = format!("测速失败，读不到内核节点表（{}）；未记 Timeout，节点不会隐藏", e);
                    push_log(shared, &format!("level=error {}", msg));
                    return Err(msg);
                }
            };
            let proxies = p.get("proxies").and_then(|v| v.as_object()).cloned().unwrap_or_default();
            let names: Vec<String> = if group == "全部" {
                proxies.values().filter(|x| x.get("all").is_none())
                    .filter_map(|x| x.get("name").and_then(|v| v.as_str()).map(|s| s.to_string()))
                    .filter(|n| !["DIRECT", "REJECT"].contains(&n.as_str())).collect()
            } else if let Some(all) = proxies.get(&group).and_then(|g| g.get("all")).and_then(|v| v.as_array()) {
                all.iter().filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .filter(|n| proxies.get(n).map(|g| g.get("all").is_none()).unwrap_or(true)).collect()
            } else if proxies.contains_key(&group) { vec![group] } else { Vec::new() };
            let total = names.len();
            let (out, infra) = delay_all(names);
            // 内核常驻：测速完不杀内核
            if !infra.is_empty() {
                // 基础设施失败的节点不在结果表里：不写 delay、不进历史判定、不隐藏；真实原因写 error.log
                push_log(shared, &format!("level=error 测速有 {} 个节点因内核/接口问题没测成（未记 Timeout、不会隐藏），首个原因：{}",
                    infra.len(), infra[0]));
                if out.as_object().map(|o| o.is_empty()).unwrap_or(true) && total > 0 {
                    return Err(format!("测速失败：{}（未记 Timeout，节点不会隐藏，详情看 error.log）", infra[0]));
                }
            }
            Ok(out)
        }
        "select-node" => {
            let name = arg_str(arg);
            let snapshot_state = || { let sh = lock_bg(&shared); sh.state.clone() };
            let p = if core_running(shared) {
                core_api("GET", "/proxies", None).unwrap_or_else(|_| static_proxies(&snapshot_state()))
            } else { static_proxies(&snapshot_state()) };
            if ["全球智能", "香港智能", "AI专用"].contains(&name.as_str()) {
                let previous_state = { let sh = lock_bg(&shared); sh.state.clone() };
                let mut tx = tx_begin(shared, "select-node");
                let gn = {
                    let mut sh = lock_bg(&shared);
                    let sel = sh.state.get("selectedGroup").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let gn = if subs(&sh.state).iter().any(|x| x.get("name").and_then(|v| v.as_str()) == Some(sel.as_str())) { sel }
                        else { current_sub(&sh.state).and_then(|s| s.get("name").and_then(|v| v.as_str()).map(|x| x.to_string()))
                            .unwrap_or_else(|| p.get("proxies").and_then(|x| x.get("PROXY")).and_then(|g| g.get("now")).and_then(|v| v.as_str()).unwrap_or("").to_string()) };
                    if let Some(o) = sh.state.as_object_mut() {
                        o.insert("selectedGroup".into(), json!(gn));
                        o.insert("selectedNode".into(), json!(name));
                    }
                    commit_state_guard(shared, sh)?;
                    gn
                };
                tx.step("提交智能分组节点选择到状态文件", true, "");
                if core_running(shared) {
                    for (step_name, path, body) in [
                        ("切换智能分组节点", format!("/proxies/{}", url_encode(&gn)), json!({"name": name})),
                        ("切换 PROXY 到智能分组", "/proxies/PROXY".to_string(), json!({"name": gn})),
                        ("切换 GLOBAL 到 PROXY", "/proxies/GLOBAL".to_string(), json!({"name": "PROXY"})),
                    ] {
                        if let Err(e) = core_api("PUT", &path, Some(&body)) {
                            tx.step(step_name, false, &e);
                            tx_fail_and_rollback(shared, &mut tx, &previous_state, step_name, &e, true);
                            return Err(e);
                        }
                        tx.step(step_name, true, "");
                    }
                } else {
                    tx.step("内核未运行，选择在启动后生效", true, "");
                }
                tx.commit();
                return Ok(Value::Null);
            }
            let sub_names: Vec<String> = { let sh = lock_bg(&shared);
                subs(&sh.state).iter().filter_map(|s| s.get("name").and_then(|v| v.as_str()).map(|x| x.to_string())).collect() };
            let grp = p.get("proxies").and_then(|v| v.as_object()).and_then(|proxies| {
                proxies.values().find(|g| {
                    let all: Vec<String> = g.get("all").and_then(|v| v.as_array())
                        .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
                    all.contains(&name) && g.get("name").and_then(|v| v.as_str()).map(|n| sub_names.contains(&n.to_string())).unwrap_or(false)
                }).and_then(|g| g.get("name").and_then(|v| v.as_str()).map(|s| s.to_string()))
            }).ok_or("找不到这个节点所属的订阅分组")?;
            let previous_state = { let sh = lock_bg(&shared); sh.state.clone() };
            let mut tx = tx_begin(shared, "select-node");
            {
                let mut sh = lock_bg(&shared);
                let list = subs(&sh.state);
                if let Some(o) = sh.state.as_object_mut() {
                    o.insert("selectedGroup".into(), json!(grp));
                    o.insert("selectedNode".into(), json!(name));
                    if let Some(s) = list.iter().find(|x| x.get("name").and_then(|v| v.as_str()) == Some(grp.as_str())) {
                        o.insert("currentSubId".into(), s.get("id").cloned().unwrap_or(Value::Null));
                    }
                }
                commit_state_guard(shared, sh)?;
            }
            tx.step("提交节点选择到状态文件", true, "");
            if core_running(shared) {
                for (step_name, path, body) in [
                    ("切换订阅分组节点", format!("/proxies/{}", url_encode(&grp)), json!({"name": name})),
                    ("切换 PROXY 到订阅分组", "/proxies/PROXY".to_string(), json!({"name": grp})),
                    ("切换 GLOBAL 到 PROXY", "/proxies/GLOBAL".to_string(), json!({"name": "PROXY"})),
                ] {
                    if let Err(e) = core_api("PUT", &path, Some(&body)) {
                        tx.step(step_name, false, &e);
                        tx_fail_and_rollback(shared, &mut tx, &previous_state, step_name, &e, true);
                        return Err(e);
                    }
                    tx.step(step_name, true, "");
                }
            } else {
                tx.step("内核未运行，选择在启动后生效", true, "");
            }
            tx.commit();
            Ok(Value::Null)
        }
        "speedtest" => {
            let direct = download_test(shared, false);
            let proxy = if core_running(shared) { download_test(shared, true) } else { json!({"ok": false, "err": "先打开上网"}) };
            if proxy.get("ok").and_then(|v| v.as_bool()) == Some(true) {
                shared.lock_stats().last_proxy_speed = Some(proxy.clone());
            }
            Ok(json!({"direct": direct, "proxy": proxy}))
        }
        "copy-text" => { clipboard_write(&arg_str(arg))?; Ok(json!(true)) }
        "read-clipboard" => Ok(json!(clipboard_read())),
        "proxy-info" => proxy_info(shared),
        "node-detail" => node_detail(shared, &arg_str(arg)),
        "settings" => settings(shared, arg),
        "geo-update" => {
            // 运行时 geo 固定校验：不再触发内核联网下载未校验的 latest；
            // 复检/恢复包内固定版本 geo，内核在跑时热重载配置使其生效。
            let app = { lock_bg(shared).ui.app.clone() };
            let dir = data_dir().join("mihomo");
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            ensure_pinned_geo_files(&app, &dir)?;
            if core_running(shared) { reload_config_tx(shared)?; }
            Ok(json!("GeoData 已校验为固定版本（SHA-256 一致），未联网下载"))
        }
        "save-traffic-log" => {
            // P1-001：只接受字符串且限制大小。旧写法 arg_str 对非字符串返回空串，会直接把流量账本覆盖成空文件
            let text = arg.as_str().ok_or("traffic.log 内容不对：必须是字符串（未保存）")?;
            if text.len() > 32 * 1024 * 1024 { return Err("traffic.log 内容过大（超过 32MB），未保存".into()); }
            let text = text.to_string();
            let f = traffic_log_file();
            if let Some(d) = f.parent() { std::fs::create_dir_all(d).map_err(|e| e.to_string())?; }
            std::fs::write(&f, &text).map_err(|e| e.to_string())?;
            Ok(json!({"size": text.len(), "msg": "traffic.log 已保存"}))
        }
        "read-traffic-log" => {
            let f = traffic_log_file();
            let size = std::fs::metadata(&f).map(|m| m.len()).unwrap_or(0);
            let text = std::fs::read_to_string(&f).unwrap_or_default();
            Ok(json!({"size": size, "text": text}))
        }
        "traffic-log-size" => Ok(json!({"size": std::fs::metadata(traffic_log_file()).map(|m| m.len()).unwrap_or(0)})),
        "open-log-dir" => { open_path(&data_dir()); Ok(json!("")) }
        "hide-window" => {
            if let Some(app) = shared.lock_ui().app.clone() {
                if let Some(w) = app.get_webview_window("main") { let _ = w.hide(); }
            }
            Ok(json!(true))
        }
        "rules-info" => {
            // P0-001：规则展开（含条订阅规则解析）在锁外做，锁内只取快照
            let state_snapshot = { let sh = lock_bg(&shared); sh.state.clone() };
            let entries = build_rule_entries(&state_snapshot);
            let (mut by_target, mut by_type, mut by_source) = (Map::new(), Map::new(), Map::new());
            let mut rules = Vec::new();
            for (i, (rule, source)) in entries.iter().enumerate() {
                let p: Vec<&str> = rule.split(',').collect();
                let ti = if p[p.len() - 1].eq_ignore_ascii_case("no-resolve") { p.len() - 2 } else { p.len() - 1 };
                let target = p[ti].to_uppercase();
                for (map, key) in [(&mut by_target, target.clone()), (&mut by_type, p[0].to_string()), (&mut by_source, source.clone())] {
                    let c = map.get(&key).and_then(|v| v.as_u64()).unwrap_or(0);
                    map.insert(key, json!(c + 1));
                }
                rules.push(json!({"index": i + 1, "rule": rule, "type": p[0],
                  "payload": p[1..ti].join(","), "target": target, "source": source}));
            }
            Ok(json!({"total": rules.len(), "rules": rules, "byTarget": by_target, "byType": by_type,
              "bySource": by_source, "custom": state_snapshot.get("customRules").cloned().unwrap_or(json!([])),
              "subscription": by_source.get("订阅自带").cloned().unwrap_or(json!(0)),
              "disabledCount": state_snapshot.get("disabledRules").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0)}))
        }
        "add-rule" => {
            let r = arg_str(arg).trim().to_string();
            let norm = normalize_rule(&r).ok_or("格式不对，照这样写：DOMAIN-SUFFIX,example.com,PROXY")?;
            let previous_state = { let sh = lock_bg(&shared); sh.state.clone() };
            let mut tx = tx_begin(shared, "rule-add");
            {
                let mut sh = lock_bg(&shared);
                let mut disabled: Vec<Value> = sh.state.get("disabledRules").and_then(|v| v.as_array()).cloned().unwrap_or_default();
                disabled.retain(|x| x.as_str() != Some(norm.as_str()));
                let mut custom: Vec<Value> = sh.state.get("customRules").and_then(|v| v.as_array()).cloned().unwrap_or_default();
                if !custom.iter().any(|x| x.as_str() == Some(norm.as_str())) && !build_rules(&sh.state).contains(&norm) {
                    custom.push(json!(norm));
                }
                if let Some(o) = sh.state.as_object_mut() {
                    o.insert("disabledRules".into(), Value::Array(disabled));
                    o.insert("customRules".into(), Value::Array(custom));
                }
                commit_state_guard(shared, sh)?;
            }
            tx.step("提交新规则到状态文件", true, "");
            let running = core_running(shared);
            if running {
                tx_commit_and_reload(shared, &mut tx, &previous_state, "热重载内核应用新规则")?;
            } else {
                tx.step("内核未运行，新规则在启动后生效", true, "");
                tx.commit();
            }
            push_log(shared, &format!("手动加规则：{}", norm));
            Ok(json!(format!("已加规则 {}{}", norm, if running { "，已生效" } else { "，内核启动后生效" })))
        }
        "delete-rule" => {
            let rule = arg_str(arg).trim().to_string();
            // P1-001：空规则不能写进 disabledRules，也不触发重载
            if rule.is_empty() { return Err("要删除的规则不能为空（未修改任何规则）".into()); }
            let previous_state = { let sh = lock_bg(&shared); sh.state.clone() };
            let mut tx = tx_begin(shared, "rule-delete");
            {
                let mut sh = lock_bg(&shared);
                let mut custom: Vec<Value> = sh.state.get("customRules").and_then(|v| v.as_array()).cloned().unwrap_or_default();
                let mut disabled: Vec<Value> = sh.state.get("disabledRules").and_then(|v| v.as_array()).cloned().unwrap_or_default();
                if custom.iter().any(|x| x.as_str() == Some(rule.as_str())) {
                    custom.retain(|x| x.as_str() != Some(rule.as_str()));
                } else if !disabled.iter().any(|x| x.as_str() == Some(rule.as_str())) {
                    disabled.push(json!(rule));
                }
                if let Some(o) = sh.state.as_object_mut() {
                    o.insert("customRules".into(), Value::Array(custom));
                    o.insert("disabledRules".into(), Value::Array(disabled));
                }
                commit_state_guard(shared, sh)?;
            }
            tx.step("提交规则删除到状态文件", true, "");
            if core_running(shared) {
                tx_commit_and_reload(shared, &mut tx, &previous_state, "热重载内核应用规则删除")?;
            } else {
                tx.step("内核未运行，规则删除在启动后生效", true, "");
                tx.commit();
            }
            push_log(shared, &format!("删除规则：{}", rule));
            Ok(json!(format!("已删规则 {}", rule)))
        }
        "restore-rules" => {
            let previous_state = { let sh = lock_bg(&shared); sh.state.clone() };
            let mut tx = tx_begin(shared, "rule-restore");
            let n = { let mut sh = lock_bg(&shared);
                let n = sh.state.get("disabledRules").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0);
                if let Some(o) = sh.state.as_object_mut() { o.insert("disabledRules".into(), json!([])); }
                commit_state_guard(shared, sh)?; n };
            tx.step("提交恢复规则到状态文件", true, "");
            if core_running(shared) {
                tx_commit_and_reload(shared, &mut tx, &previous_state, "热重载内核恢复被删规则")?;
            } else {
                tx.step("内核未运行，恢复规则在启动后生效", true, "");
                tx.commit();
            }
            Ok(json!(format!("已恢复 {} 条被删的规则", n)))
        }
        "connections" => {
            // 连接页（P2）：只读内核 /connections，字段脱敏映射（不透传内核原始对象）。
            // 内核没跑时返回空列表+coreRunning:false，不报错让页面空白。
            if !core_running(shared) {
                return Ok(json!({"connections": [], "downloadTotal": 0, "uploadTotal": 0, "coreRunning": false}));
            }
            let c = core_api("GET", "/connections", None)?;
            Ok(sanitize_connections(&c))
        }
        "close-connection" => {
            // 关闭单条连接：敏感通道，只许打包界面（热更新白名单不含此通道）。
            let id = arg_str(arg);
            if id.is_empty() || id.len() > 128 || !id.chars().all(|c| c.is_ascii_alphanumeric() || "-_".contains(c)) {
                return Err("连接 id 不对，未关闭".into());
            }
            core_api("DELETE", &format!("/connections/{}", id), None)?;
            Ok(json!("连接已关闭"))
        }
        "logs" => {
            let f = core_log_file();
            let mut lines: Vec<String> = Vec::new();
            if let Ok(mut fh) = std::fs::File::open(&f) {
                let size = fh.metadata().map(|m| m.len()).unwrap_or(0);
                let len = size.min(1024 * 1024);
                use std::io::{Seek, SeekFrom};
                let _ = fh.seek(SeekFrom::Start(size - len));
                let mut buf = vec![0u8; len as usize];
                let _ = fh.read_exact(&mut buf);
                lines = String::from_utf8_lossy(&buf).lines().filter(|l| !l.is_empty())
                    .map(|s| s.to_string()).collect();
                if lines.len() > 3000 { lines = lines.split_off(lines.len() - 3000); }
            }
            let mut counts = Map::new();
            let logs: Vec<Value> = lines.iter().map(|line| {
                let lv = log_level_of(line);
                let c = counts.get(&lv).and_then(|v| v.as_u64()).unwrap_or(0);
                counts.insert(lv.clone(), json!(c + 1));
                json!({"level": lv, "line": line})
            }).collect();
            let log_level = lock_bg(&shared).state.get("logLevel").cloned().unwrap_or(json!("warning"));
            Ok(json!({"logs": logs, "counts": counts, "logLevel": log_level,
              "errorLog": error_log_file().to_string_lossy(),
              "errorLogSize": std::fs::metadata(error_log_file()).map(|m| m.len()).unwrap_or(0)}))
        }
        "get-global-extend" => {
            let sh = lock_bg(&shared);
            let key = if arg_str(arg) == "script" { "globalScript" } else { "globalMerge" };
            Ok(json!(sh.state.get(key).and_then(|v| v.as_str()).unwrap_or("")))
        }
        "save-global-extend" => {
            let kind = arg.get("kind").and_then(|v| v.as_str()).unwrap_or("");
            if kind != "script" && kind != "merge" { return Err("扩展配置类型无效".into()); }
            let text = arg.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string();
            if text.len() > 1024 * 1024 { return Err("扩展配置超过 1 MiB 限制".into()); }
            if kind == "merge" && !text.trim().is_empty() {
                let doc = parse_yaml(&text).filter(|v| v.is_object()).ok_or("globalMerge 必须是有效的 YAML 对象，未保存")?;
                // 安全项2：与 save-kernel-config 共用黑名单且递归检查，堵 providers/external-ui/listeners 等绕过
                if let Some(key) = find_forbidden_config_key(&doc, "") {
                    return Err(format!("globalMerge 不允许包含应用管理/危险字段 {}，未保存", key));
                }
            }
            let previous = { let sh = lock_bg(&shared); sh.state.clone() };
            let mut candidate = previous.clone();
            if let Some(o) = candidate.as_object_mut() {
                o.insert(if kind == "script" { "globalScript".into() } else { "globalMerge".into() }, json!(text));
            }
            let mut tx = tx_begin(shared, "global-extend");
            if let Err(e) = commit_candidate_state(shared, &previous, candidate.clone()) {
                let compensation = vec![TxStep { name: "确认状态未被修改".into(), ok: true, note: "候选提交失败，内存与磁盘保持原快照".into() }];
                tx.fail("提交扩展配置到状态文件", &e, compensation, true);
                return Err(e);
            }
            tx.step("提交扩展配置到状态文件", true, "");
            if let Err(apply_error) = reload_core(shared) {
                tx.step("热重载扩展配置", false, &apply_error);
                // 回滚同样走锁外提交（期望值=刚写入的 candidate，避免覆盖并发改动）
                let rollback = commit_candidate_state(shared, &candidate, previous.clone());
                let reload_old = if rollback.is_ok() { reload_core(shared) } else { Err("未能恢复磁盘状态".into()) };
                let (rollback_ok, reload_ok) = (rollback.is_ok(), reload_old.is_ok());
                let msg = format!("扩展配置应用失败：{}；状态回滚：{}；旧配置恢复：{}",
                    apply_error, rollback.err().unwrap_or_else(|| "成功".into()),
                    reload_old.err().unwrap_or_else(|| "成功".into()));
                let compensation = vec![
                    TxStep { name: "回滚扩展配置到操作前快照".into(), ok: rollback_ok, note: String::new() },
                    TxStep { name: "按旧配置热重载内核".into(), ok: reload_ok, note: String::new() },
                ];
                tx.fail("热重载扩展配置", &msg, compensation, rollback_ok && reload_ok);
                return Err(msg);
            }
            tx.step("热重载扩展配置", true, "");
            tx.commit();
            if kind == "script" {
                // P2-003：mihomo 不执行 Clash 旧版 globalScript（JS 脚本引擎不存在），文本仅保存不生效，不宣称有效
                Ok(json!("脚本文本已保存，但当前 mihomo 内核不执行 globalScript（未生效，仅作保留）"))
            } else {
                Ok(json!("已保存并生效"))
            }
        }
        "clear-logs" => {
            { let mut ui = shared.lock_ui(); ui.logs.clear(); ui.log_pending.clear(); }
            let _ = std::fs::write(core_log_file(), "");
            Ok(json!("日志已清空"))
        }
        "reorder-subs" => {
            let ids: Vec<String> = arg.as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
            let mut tx = tx_begin(shared, "sub-update");
            let mut sh = lock_bg(&shared);
            let mut list = subs(&sh.state);
            list.sort_by_key(|s| ids.iter().position(|id| Some(id.as_str()) == s.get("id").and_then(|v| v.as_str())).unwrap_or(usize::MAX));
            if let Some(o) = sh.state.as_object_mut() { o.insert("subscriptions".into(), Value::Array(list)); }
            commit_state_guard(shared, sh)?;
            tx.step("提交订阅顺序到状态文件", true, "");
            tx.commit();
            Ok(json!("订阅顺序已保存"))
        }
        "rename-sub" => {
            let id = arg.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let name = arg.get("name").and_then(|v| v.as_str()).unwrap_or("").trim().to_string();
            if name.is_empty() { return Err("名字不能为空".into()); }
            if RESERVED.contains(&name.as_str()) { return Err("这个名字和内置分组（全球智能/香港智能/AI专用等）冲突，换一个".into()); }
            let old_name = {
                let sh = lock_bg(&shared);
                let list = subs(&sh.state);
                if list.iter().any(|x| x.get("id").and_then(|v| v.as_str()) != Some(id.as_str())
                    && x.get("name").and_then(|v| v.as_str()) == Some(name.as_str())) {
                    return Err("已有同名订阅".into());
                }
                list.iter().find(|x| x.get("id").and_then(|v| v.as_str()) == Some(id.as_str()))
                    .ok_or("订阅不存在")?.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string()
            };
            let previous_state = { let sh = lock_bg(&shared); sh.state.clone() };
            let mut tx = tx_begin(shared, "sub-update");
            {
                let mut sh = lock_bg(&shared);
                let mut list = subs(&sh.state);
                for s in list.iter_mut() {
                    if s.get("id").and_then(|v| v.as_str()) == Some(id.as_str()) {
                        if let Some(o) = s.as_object_mut() { o.insert("name".into(), json!(name)); }
                    }
                }
                if let Some(o) = sh.state.as_object_mut() {
                    o.insert("subscriptions".into(), Value::Array(list));
                    if o.get("selectedGroup").and_then(|v| v.as_str()) == Some(old_name.as_str()) {
                        o.insert("selectedGroup".into(), json!(name));
                    }
                    let prefix = format!("[{}] ", old_name);
                    if let Some(node) = o.get("selectedNode").and_then(|v| v.as_str()).map(|s| s.to_string()) {
                        if node.starts_with(&prefix) {
                            o.insert("selectedNode".into(), json!(format!("[{}] {}", name, &node[prefix.len()..])));
                        }
                    }
                }
                commit_state_guard(shared, sh)?;
            }
            tx.step("提交订阅改名到状态文件", true, "");
            tx_commit_and_reload(shared, &mut tx, &previous_state, "热重载内核应用订阅改名")?;
            Ok(Value::Null)
        }
        "get-sub-url" => {
            let sh = lock_bg(&shared);
            Ok(json!(subs(&sh.state).into_iter().find(|x| x.get("id").and_then(|v| v.as_str()) == Some(arg_str(arg).as_str()))
                .and_then(|s| s.get("url").and_then(|v| v.as_str()).map(|x| x.to_string())).unwrap_or_default()))
        }
        "get-sub-profile" => {
            let sh = lock_bg(&shared);
            Ok(json!(subs(&sh.state).into_iter().find(|x| x.get("id").and_then(|v| v.as_str()) == Some(arg_str(arg).as_str()))
                .and_then(|s| s.get("raw").and_then(|v| v.as_str()).map(|x| x.to_string())).unwrap_or_default()))
        }
        "save-sub-profile" => {
            let id = arg.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let text = arg.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let doc = parse_yaml(&text).ok_or("配置文件里没有 proxies 节点，没保存")?;
            let proxies = doc.get("proxies").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            if proxies.is_empty() { return Err("配置文件里没有 proxies 节点，没保存".into()); }
            if !{ let sh = lock_bg(&shared); subs(&sh.state).iter().any(|x| x.get("id").and_then(|v| v.as_str()) == Some(id.as_str())) } {
                return Err("订阅不存在".into());
            }
            let previous_state = { let sh = lock_bg(&shared); sh.state.clone() };
            let mut tx = tx_begin(shared, "sub-update");
            {
                let mut sh = lock_bg(&shared);
                let mut list = subs(&sh.state);
                let s = list.iter_mut().find(|x| x.get("id").and_then(|v| v.as_str()) == Some(id.as_str()))
                    .ok_or("订阅不存在")?;
                if let Some(o) = s.as_object_mut() {
                    o.insert("raw".into(), json!(text));
                    o.insert("count".into(), json!(proxies.len()));
                    o.insert("types".into(), count_types(&proxies));
                }
                if let Some(o) = sh.state.as_object_mut() { o.insert("subscriptions".into(), Value::Array(list)); }
                commit_state_guard(shared, sh)?;
            }
            tx.step("提交订阅配置文件到状态文件", true, "");
            tx_commit_and_reload(shared, &mut tx, &previous_state, "热重载内核应用订阅配置")?;
            Ok(json!("订阅配置文件已保存并热更新"))
        }
        "get-kernel-config" => {
            let sh = lock_bg(&shared);
            let mut infra = infra_config(&sh.state)?;
            if let Some(m) = sh.state.get("globalMerge").and_then(|v| v.as_str()).and_then(parse_yaml) {
                if let (Some(io), Some(mo)) = (infra.as_object_mut(), m.as_object()) {
                    let mut mo = mo.clone(); strip_forbidden_config_keys(&mut mo);
                    for (k, v) in mo { io.insert(k, v); }
                }
            }
            if let Some(ov) = sh.state.get("kernelConfigOverride").and_then(|v| v.as_object()) {
                if let Some(io) = infra.as_object_mut() {
                    let mut ov = ov.clone(); strip_forbidden_config_keys(&mut ov);
                    for (k, v) in ov { io.insert(k, v); }
                }
            }
            // 安全项1：controller secret 明文绝不下发界面（热更新界面也不该拿到），
            // 直接删字段；save-kernel-config 本来就剔除 secret，保存回写不受影响。
            if let Some(io) = infra.as_object_mut() { io.remove("secret"); }
            Ok(json!(format!("# 内核基础设施配置：节点/分组/规则由订阅生成，secret 由应用管理，均不在此显示、不可在此修改\n{}", to_yaml(&infra))))
        }
        "save-kernel-config" => save_kernel_config(shared, &arg_str(arg)),
        // P0-003/P0-004：事务状态、未完成事务恢复重试（恢复只做核对性补偿，不重复执行原写操作）
        "tx-status" => Ok(tx_status_value()),
        "tx-retry" => Ok(recover_pending_transactions(shared)),
        // P2-001/002/003/004/005：链路诊断、节点健康分层、特权助手完整性、globalScript 诚实声明、脱敏诊断包
        "link-diag" => link_diag(shared),
        "node-health" => node_health(shared, arg),
        "helper-integrity" => Ok(helper_integrity_report(shared)),
        "global-script-status" => Ok(global_script_capability()),
        "diagnostics" => Ok(build_diagnostics_bundle(shared)),
        "export-diagnostics" => export_diagnostics(shared),
        "version" => {
            if core_running(shared) {
                if let Ok(v) = core_api("GET", "/version", None) { return Ok(v); }
            }
            let has = { let sh = lock_bg(&shared); !subs(&sh.state).is_empty() };
            Ok(json!({"version": if has { "内核启动中（打包 v1.19.35）" } else { "未导入订阅（打包 v1.19.35）" }}))
        }
        other => Err(format!("未知接口：{}", other)),
    }
    })();
    if result.is_err() && !is_switch_channel(channel) {
        let changed = shared.lock().map(|sh| sh.state != previous_state).unwrap_or(false);
        if changed {
            match restore_state(shared, &previous_state) {
                Ok(()) => {
                    if core_running(shared) {
                        if let Err(e) = reload_core(shared) {
                            push_log(shared, &format!("level=error IPC 状态已回滚，但运行时恢复失败：{}", e));
                        }
                    }
                }
                Err(e) => push_log(shared, &format!("level=error IPC 操作失败且状态回滚失败，磁盘/运行时需恢复检查：{}", e)),
            }
        }
    }
    result
}
fn normalize_rule(r: &str) -> Option<String> {
    let parts: Vec<&str> = r.split(',').map(|x| x.trim()).collect();
    let types = ["DOMAIN","DOMAIN-SUFFIX","DOMAIN-KEYWORD","IP-CIDR","IP-CIDR6","GEOIP","GEOSITE","PROCESS-NAME","MATCH"];
    if parts.len() < 2 || !types.contains(&parts[0].to_uppercase().as_str()) { return None; }
    let ty = parts[0].to_uppercase();
    if ty == "MATCH" {
        if parts.len() != 2 || !["PROXY","DIRECT","REJECT"].contains(&parts[1].to_uppercase().as_str()) { return None; }
        return Some(format!("MATCH,{}", parts[1].to_uppercase()));
    }
    if parts.len() < 3 || parts[1].is_empty() { return None; }
    let target = parts[2].to_uppercase();
    if !["PROXY","DIRECT","REJECT"].contains(&target.as_str()) { return None; }
    let no_resolve = parts.len() > 3 && parts[3].eq_ignore_ascii_case("no-resolve");
    if parts.len() > 4 || (parts.len() == 4 && !no_resolve) { return None; }
    Some(format!("{},{},{}{}", ty, parts[1], target, if no_resolve { ",no-resolve" } else { "" }))
}
fn node_detail(shared: &SharedState, name: &str) -> Result<Value, String> {
    let mut target = name.trim().to_string();
    if core_running(shared) {
        if let Ok(p) = core_api("GET", "/proxies", None) {
            for _ in 0..5 {
                match p.get("proxies").and_then(|x| x.get(&target)).and_then(|g| g.get("now")).and_then(|v| v.as_str()) {
                    Some(n) if n != target => target = n.to_string(),
                    _ => break,
                }
            }
        }
    }
    let bare = strip_sub_prefix(&target);
    let list = { let sh = lock_bg(&shared); subs(&sh.state) };
    for sub in list {
        let doc = match parse_subscription(&sub) { Some(d) => d, None => continue };
        let n = doc.get("proxies").and_then(|v| v.as_array()).cloned().unwrap_or_default()
            .into_iter().find(|x| x.get("name").and_then(|v| v.as_str()).map(|s| s.trim()) == Some(bare.trim()));
        let n = match n { Some(n) => n, None => continue };
        let ty = normalize_type(n.get("type").and_then(|v| v.as_str()).unwrap_or(""));
        let uuid = n.get("uuid").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let reality = n.get("reality-opts").is_some() || n.get("reality").is_some();
        let tls = n.get("tls").and_then(|v| v.as_bool()).unwrap_or(false)
            || ["trojan", "hysteria2", "tuic", "anytls"].contains(&ty.as_str());
        let cipher = n.get("cipher").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let mut enc: Vec<String> = Vec::new();
        if reality { enc.push("Reality".into()); }
        if n.get("flow").and_then(|v| v.as_str()).map(|s| !s.is_empty()).unwrap_or(false) { enc.push("Vision".into()); }
        if !cipher.is_empty() && cipher != "none" { enc.push(cipher.clone()); }
        if enc.is_empty() {
            enc.push(if ty == "wireguard" { "Noise".into() } else if tls { "TLS".into() }
                else if ty == "vless" { "none（靠 TLS/Reality）".into() } else { "无".into() });
        } else if tls && !reality && ty != "ss" { enc.push("TLS".into()); }
        enc.dedup();
        let (cred_label, cred_value) = if !uuid.is_empty() {
            ("UUID", format!("{}…{}", uuid.chars().take(4).collect::<String>(), uuid.chars().rev().take(4).collect::<String>().chars().rev().collect::<String>()))
        } else if n.get("password").is_some() { ("密码", "已设置（不显示）".into()) }
        else if n.get("private-key").is_some() { ("私钥", "已设置（不显示）".into()) }
        else if n.get("username").is_some() { ("账号", "已设置（不显示）".into()) }
        else { ("凭据", "订阅里没写".into()) };
        return Ok(json!({"server": n.get("server").cloned().unwrap_or(json!("")),
          "port": n.get("port").cloned().unwrap_or(json!("")),
          "type": n.get("type").and_then(|v| v.as_str()).unwrap_or("").to_uppercase(),
          "cipher": cipher, "flow": n.get("flow").cloned().unwrap_or(json!("")),
          "network": n.get("network").cloned().unwrap_or(json!("")),
          "reality": reality, "tls": tls,
          "udp": n.get("udp").and_then(|v| v.as_bool()).unwrap_or(true),
          "encryption": enc.join(" · "), "credLabel": cred_label, "credValue": cred_value,
          "uuidMasked": if uuid.is_empty() { String::new() } else { format!("{}…{}", uuid.chars().take(4).collect::<String>(), uuid.chars().rev().take(4).collect::<String>().chars().rev().collect::<String>()) }}));
    }
    push_log(shared, &format!("level=warning 节点详情没找到：{}（订阅原文里没有同名节点）", target));
    Ok(Value::Null)
}
/// 设置 effects 映射（P1，对标 Clash Verge feat/effects.rs 纪律）：
/// 每个设置字段改动只触发表里声明的副作用，不再散落在各分支手写布尔。
/// port→热重载+按新端口重新接管；autostart→LaunchAgent；配置类→只热重载配置；
/// subAutoUpdateHours→只改自动更新节奏（后台循环每分钟读新值），不重载内核。
/// 纯函数：只看本次提交里出现且与旧值不同的字段，去重保序。
fn setting_effects(s: &Value, old: &Value) -> Vec<&'static str> {
    const TABLE: &[(&str, &[&str])] = &[
        ("port", &["reload-core", "reapply-system-proxy"]),
        ("autostart", &["launch-agent"]),
        ("logLevel", &["reload-config"]),
        ("allowLan", &["reload-config"]),
        ("dnsOverride", &["reload-config"]),
        ("ipv6", &["reload-config"]),
        ("tunSettings", &["reload-config"]),
        ("subAutoUpdateHours", &["reschedule-sub-auto"]),
    ];
    let mut out: Vec<&'static str> = Vec::new();
    for (field, effects) in TABLE {
        if let Some(v) = s.get(field) {
            if old.get(field) != Some(v) {
                for e in *effects { if !out.contains(e) { out.push(e); } }
            }
        }
    }
    out
}
fn settings(shared: &SharedState, s: &Value) -> Result<Value, String> {
    // P1-001：参数必须是对象。旧写法传 null/字符串/数字时所有字段都是 None，却仍写盘并返回「设置已保存」
    if !s.is_object() { return Err("设置参数不对：必须是对象（例如 {port:47617, autostart:true}），未保存".into()); }
    let mut port_changed = false;
    let mut autostart_update = None;
    // effects 在校验/提交前按旧状态算好，后面所有副作用只认这张表
    let effects = { let sh = lock_bg(&shared); setting_effects(s, &sh.state) };
    let need_reload_config = effects.contains(&"reload-config");
    let (old_state, mut tx) = {
        // P0-001：先在无锁态构造候选状态，再走 commit_candidate_state（写盘不占 Shared 锁）
        let previous = { let sh = lock_bg(&shared); sh.state.clone() };
        let mut st = previous.clone();
        if let Some(o) = st.as_object_mut() {
            if let Some(p) = s.get("port") {
                if !p.is_null() && p.as_u64().unwrap_or(0) > 0 {
                    let n = validate_port(p)?;
                    port_changed = n as u64 != o.get("port").and_then(|v| v.as_u64()).unwrap_or(0);
                    o.insert("port".into(), json!(n));
                }
            }
            if let Some(a) = s.get("autostart").and_then(|v| v.as_bool()) {
                o.insert("autostart".into(), json!(a));
                autostart_update = Some(a);
            }
            if let Some(l) = s.get("logLevel").and_then(|v| v.as_str()) {
                if ["debug","info","warning","error"].contains(&l) {
                    o.insert("logLevel".into(), json!(l));
                }
            }
            if let Some(a) = s.get("allowLan").and_then(|v| v.as_bool()) {
                o.insert("allowLan".into(), json!(a));
            }
            if let Some(d) = s.get("dnsOverride").and_then(|v| v.as_str()) {
                let d = d.trim();
                let is_ip = d.split('.').count() == 4 && d.split('.').all(|p| p.parse::<u8>().is_ok());
                if !d.is_empty() && !(d.starts_with("http://") || d.starts_with("https://") || is_ip) {
                    return Err("DNS 要填 DoH 地址（https://…/dns-query）或 DNS 服务器 IP".into());
                }
                o.insert("dnsOverride".into(), json!(d));
            }
            if let Some(v) = s.get("ipv6").and_then(|v| v.as_bool()) {
                o.insert("ipv6".into(), json!(v));
            }
            if let Some(t) = s.get("tunSettings") {
                // TUN 参数（参考 ClashVerge）：逐项白名单校验，非法直接报错不保存
                if !t.is_object() { return Err("TUN 设置参数不对：必须是对象，未保存".into()); }
                let stack = t.get("stack").and_then(|v| v.as_str()).unwrap_or("mixed");
                if !["system","gvisor","mixed","mips"].contains(&stack) { return Err("TUN 堆栈只能是 System / gVisor / Mixed / MIPS".into()); }
                let dns_mode = t.get("dnsMode").and_then(|v| v.as_str()).unwrap_or("hijack");
                if !["auto","disabled","native","hijack"].contains(&dns_mode) { return Err("TUN DNS 模式只能是 Auto / Disabled / Native / Hijack".into()); }
                let device = t.get("device").and_then(|v| v.as_str()).unwrap_or("utun").trim();
                if device.is_empty() || device.len() > 15 || !device.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
                    return Err("虚拟网卡名称只能是字母/数字/-/_，最长 15 个字符".into());
                }
                let mtu = t.get("mtu").and_then(|v| v.as_u64()).unwrap_or(1500);
                if !(576..=9000).contains(&mtu) { return Err("MTU 只能填 576–9000，常用 1500".into()); }
                let dns_hijack = t.get("dnsHijack").and_then(|v| v.as_str()).unwrap_or("any:53").trim();
                if dns_hijack.is_empty() || !dns_hijack.split(',').all(|p| { let p = p.trim(); p.rsplit_once(':').map(|(h, port)| !h.is_empty() && port.parse::<u16>().is_ok()).unwrap_or(false) }) {
                    return Err("DNS 劫持要填 host:port，多个用逗号分隔，例如 any:53".into());
                }
                o.insert("tunSettings".into(), json!({"stack":stack,"dnsMode":dns_mode,"device":device,
                    "autoRoute":t.get("autoRoute").and_then(|v| v.as_bool()).unwrap_or(true),
                    "strictRoute":t.get("strictRoute").and_then(|v| v.as_bool()).unwrap_or(false),
                    "autoDetectInterface":t.get("autoDetectInterface").and_then(|v| v.as_bool()).unwrap_or(true),
                    "dnsHijack":dns_hijack,"mtu":mtu}));
            }
            if let Some(h) = s.get("subAutoUpdateHours") {
                let h = h.as_u64().filter(|h| *h == 0 || (1..=168).contains(h))
                    .ok_or("订阅自动更新间隔只能填 0（关）或 1–168 小时")?;
                o.insert("subAutoUpdateHours".into(), json!(h));
            }
        }
        // 提交候选状态：写盘在 Shared 锁外；期间被其它操作改动或写盘失败都不会留下“界面成功但磁盘没变”
        // P0-003/P0-004：从这里开始建立设置事务记录（纯参数校验失败不产生事务）
        let mut tx = tx_begin(shared, "settings");
        commit_candidate_state(shared, &previous, st)?;
        tx.step("提交候选设置到状态文件", true, "");
        tx.step(&format!("设置副作用 effects：{}", if effects.is_empty() { "无".to_string() } else { effects.join(",") }), true, "");
        (previous, tx)
    };
    if let Some(enabled) = autostart_update {
        if let Err(e) = set_autostart(enabled) {
            tx.step("写入/加载开机自启 LaunchAgent", false, &e);
            let state_rollback = restore_state(shared, &old_state);
            let old_autostart = old_state.get("autostart").and_then(|v| v.as_bool()).unwrap_or(false);
            let launch_rollback = set_autostart(old_autostart);
            let state_ok = state_rollback.is_ok();
            let launch_ok = launch_rollback.is_ok();
            let compensation = vec![
                TxStep { name: "回滚状态文件到操作前快照".into(), ok: state_ok,
                    note: state_rollback.as_ref().err().cloned().unwrap_or_else(|| "已回读确认".into()) },
                TxStep { name: "回滚开机自启 LaunchAgent 到原值".into(), ok: launch_ok,
                    note: launch_rollback.as_ref().err().cloned().unwrap_or_else(|| "已回读确认".into()) },
            ];
            let msg = format!("开机自启动设置失败：{}；状态回滚：{}；系统自启动回滚：{}",
                e, state_rollback.err().unwrap_or_else(|| "成功".into()),
                launch_rollback.err().unwrap_or_else(|| "成功".into()));
            tx.fail("设置开机自启", &msg, compensation, state_ok && launch_ok);
            return Err(msg);
        }
        tx.step("写入/加载开机自启 LaunchAgent", true, "");
    }
    if port_changed && core_running(shared) {
        let _busy = proxy_busy_guard(shared);
        let was_active = shared.lock_runtime().run.desired_proxy();
        // 端口变化：先按旧租约释放旧端口的系统代理，再热重载新端口，最后按新端口重新接管主用服务
        if was_active { let _ = set_system_proxy(shared, false); }
        if let Err(e) = reload_core(shared) {
            tx.step("按新端口热重载内核", false, &e);
            let state_rollback = restore_state(shared, &old_state);
            let launch_rollback = old_state.get("autostart").and_then(|v| v.as_bool()).map(set_autostart).transpose();
            let runtime_rollback = if state_rollback.is_ok() { reload_core(shared) } else { Err("状态持久化回滚失败，未执行旧配置重载".into()) };
            let (state_ok, launch_ok, runtime_ok) = (state_rollback.is_ok(), launch_rollback.is_ok(), runtime_rollback.is_ok());
            let msg = format!("端口切换后内核重载失败：{}；状态回滚：{}；自启动回滚：{}；运行时回滚：{}；系统代理保持关闭",
                e, state_rollback.err().unwrap_or_else(|| "成功".into()),
                launch_rollback.err().unwrap_or_else(|| "成功".into()),
                runtime_rollback.err().unwrap_or_else(|| "成功".into()));
            { let mut sh = lock_bg(&shared); sh.runtime.run.mark_proxy_failed(msg.clone()); sh.ui.proxy_cache = None; }
            set_terminal_env(shared, false);
            push_log(shared, &format!("level=error {}", msg));
            let lease_left = shared.lock_runtime().proxy_lease.is_some();
            let compensation = vec![
                TxStep { name: "释放旧端口系统代理租约".into(), ok: !lease_left, note: if lease_left { "租约仍在，启动恢复将继续释放".into() } else { String::new() } },
                TxStep { name: "回滚状态文件到操作前快照".into(), ok: state_ok, note: String::new() },
                TxStep { name: "回滚开机自启到原值".into(), ok: launch_ok, note: String::new() },
                TxStep { name: "按旧配置热重载内核".into(), ok: runtime_ok, note: String::new() },
            ];
            tx.fail("按新端口热重载内核", &msg, compensation, state_ok && launch_ok && runtime_ok && !lease_left);
            return Err(msg);
        }
        tx.step("按新端口热重载内核", true, "");
        if was_active {
            if let Err(e) = reapply_system_proxy(shared) {
                tx.step("按新端口重新接管系统代理", false, &e);
                let state_rollback = restore_state(shared, &old_state);
                let launch_rollback = old_state.get("autostart").and_then(|v| v.as_bool()).map(set_autostart).transpose();
                let runtime_rollback = if state_rollback.is_ok() { reload_core(shared) } else { Err("状态回滚失败，未重载旧配置".into()) };
                let (state_ok, launch_ok, runtime_ok) = (state_rollback.is_ok(), launch_rollback.is_ok(), runtime_rollback.is_ok());
                set_terminal_env(shared, false);
                let msg = format!("系统代理重新接管失败：{}；状态回滚：{}；自启动回滚：{}；运行时回滚：{}；代理保持关闭",
                    e, state_rollback.err().unwrap_or_else(|| "成功".into()),
                    launch_rollback.err().unwrap_or_else(|| "成功".into()),
                    runtime_rollback.err().unwrap_or_else(|| "成功".into()));
                let lease_left = shared.lock_runtime().proxy_lease.is_some();
                let compensation = vec![
                    TxStep { name: "回滚状态文件到操作前快照".into(), ok: state_ok, note: String::new() },
                    TxStep { name: "回滚开机自启到原值".into(), ok: launch_ok, note: String::new() },
                    TxStep { name: "按旧配置热重载内核".into(), ok: runtime_ok, note: String::new() },
                    TxStep { name: "确认不残留新端口系统代理租约".into(), ok: !lease_left, note: if lease_left { "新租约仍在，启动恢复将继续释放".into() } else { String::new() } },
                ];
                tx.fail("按新端口重新接管系统代理", &msg, compensation, state_ok && launch_ok && runtime_ok && !lease_left);
                return Err(msg);
            }
            tx.step("按新端口重新接管系统代理", true, "");
            set_terminal_env(shared, true);
        }
        tx.commit();
        return Ok(json!(format!("设置已保存，端口已切换到 {} 并生效", state_port(shared))));
    }
    if need_reload_config && core_running(shared) {
        if let Err(e) = reload_config_tx(shared) {
            tx.step("按新设置热重载内核配置", false, &e);
            let state_rollback = restore_state(shared, &old_state);
            let launch_rollback = old_state.get("autostart").and_then(|v| v.as_bool()).map(set_autostart).transpose();
            let runtime_rollback = if state_rollback.is_ok() { reload_config_tx(shared) } else { Err("状态回滚失败，未重载旧配置".into()) };
            let (state_ok, launch_ok, runtime_ok) = (state_rollback.is_ok(), launch_rollback.is_ok(), runtime_rollback.is_ok());
            let msg = format!("设置应用失败：{}；状态回滚：{}；自启动回滚：{}；运行时回滚：{}",
                e, state_rollback.err().unwrap_or_else(|| "成功".into()),
                launch_rollback.err().unwrap_or_else(|| "成功".into()),
                runtime_rollback.err().unwrap_or_else(|| "成功".into()));
            let compensation = vec![
                TxStep { name: "回滚状态文件到操作前快照".into(), ok: state_ok, note: String::new() },
                TxStep { name: "回滚开机自启到原值".into(), ok: launch_ok, note: String::new() },
                TxStep { name: "按旧配置热重载内核".into(), ok: runtime_ok, note: String::new() },
            ];
            tx.fail("按新设置热重载内核配置", &msg, compensation, state_ok && launch_ok && runtime_ok);
            return Err(msg);
        }
        tx.step("按新设置热重载内核配置", true, "");
    }
    tx.commit();
    Ok(json!("设置已保存"))
}
fn save_kernel_config(shared: &SharedState, text: &str) -> Result<Value, String> {
    let doc = parse_yaml(text).filter(|v| v.is_object()).ok_or("YAML 格式不对，没保存")?;
    let mut over = doc.as_object().cloned().unwrap_or_default();
    // 安全项2：与 globalMerge 共用黑名单。mixed-port/tun 是本页可改项保留；
    // external-*/listeners 保留到下面做「改了就拒绝」的比对，其余危险键直接剔除。
    over.retain(|k, _| !is_forbidden_config_key(k)
        || ["mixed-port", "tun", "external-controller", "external-controller-tls",
            "external-controller-unix", "external-ui", "external-ui-url", "external-ui-name",
            "listeners"].contains(&k.as_str()));
    if let Some(p) = over.get("mixed-port").cloned() {
        over.insert("mixed-port".into(), json!(validate_port(&p)?));
    }
    let (prev_port, prev_tun, previous_state, mut tx) = {
        let sh = lock_bg(&shared);
        let previous_state = sh.state.clone();
        let prev_port = sh.state.get("port").and_then(|v| v.as_u64()).unwrap_or(MIXED_PORT as u64);
        let prev_tun = sh.state.get("tun").and_then(|v| v.as_bool()).unwrap_or(false);
        // 基础设施字段由应用统一生成：external-controller/secret/listeners 等若被改（不是原值）一律拒绝保存，
        // 防止把控制口改掉让全部 IPC/轮询/测速失联，或加冲突 listener；原值则静默剔除不写入 override
        let mut cur = infra_config(&sh.state)?;
        if let Some(m) = sh.state.get("globalMerge").and_then(|v| v.as_str()).and_then(parse_yaml) {
            if let (Some(co), Some(mo)) = (cur.as_object_mut(), m.as_object()) {
                let mut mo = mo.clone(); strip_forbidden_config_keys(&mut mo);
                for (k, v) in mo { co.insert(k, v); }
            }
        }
        for k in ["external-controller", "external-controller-tls", "external-controller-unix", "external-ui", "external-ui-url", "external-ui-name", "listeners"] {
            if let Some(nv) = over.get(k) {
                let cv = cur.get(k).cloned().unwrap_or(Value::Null);
                if *nv != cv { return Err(format!("内核配置里的 {} 由应用统一管理，不能修改（未保存）", k)); }
            }
            over.remove(k);
        }
        // 安全项2：嵌套层级的危险键（如 dns.listeners、sniffer.secret）同样拒绝；
        // tun 子树本身是本页可改项，检查时先摘掉再查其余部分。
        {
            let mut rest = over.clone();
            rest.remove("tun"); rest.remove("mixed-port");
            if let Some(key) = find_forbidden_config_key(&Value::Object(rest), "") {
                return Err(format!("内核配置不允许包含应用管理/危险字段 {}，未保存", key));
            }
        }
        if let Some(nv) = over.get("tun").and_then(|t| t.get("enable")).and_then(|v| v.as_bool()) {
            if nv != prev_tun {
                // TUN 开关必须走首页同款带接管验证/回滚的路径，配置文件直改 enable 不校验 utun/分流路由
                return Err("TUN 开关请用首页「TUN 模式」切换（带虚拟网卡接管验证与失败回滚），配置文件里改 tun.enable 未保存".into());
            }
        }
        let mut candidate = previous_state.clone();
        if let Some(o) = candidate.as_object_mut() {
            o.insert("kernelConfigOverride".into(), Value::Object(over.clone()));
            if let Some(p) = over.get("mixed-port").and_then(|v| v.as_u64()) { o.insert("port".into(), json!(p)); }
            if let Some(t) = over.get("tun").and_then(|t| t.get("enable")).and_then(|v| v.as_bool()) { o.insert("tun".into(), json!(t)); }
            if let Some(m) = over.get("mode").and_then(|v| v.as_str()) {
                if ["rule","global","direct"].contains(&m) { o.insert("mode".into(), json!(m)); }
            }
            if let Some(a) = over.get("allow-lan").and_then(|v| v.as_bool()) { o.insert("allowLan".into(), json!(a)); }
            if let Some(v) = over.get("ipv6").and_then(|v| v.as_bool()) { o.insert("ipv6".into(), json!(v)); }
        }
        let new_tun = over.get("tun").and_then(|t| t.get("enable")).and_then(|v| v.as_bool());
        // 离开共享锁后再提交候选状态（P0-001：写盘不再持有 Shared 锁）
        drop(sh);
        let mut tx = tx_begin(shared, "kernel-config");
        commit_candidate_state(shared, &previous_state, candidate.clone())?;
        tx.step("提交内核基础设施配置覆盖到状态文件", true, "");
        if let Some(t) = new_tun { shared.lock_runtime().run.tun = t; }
        (prev_port, prev_tun, previous_state, tx)
    };
    let (new_port, new_tun) = { let sh = lock_bg(&shared);
        (sh.state.get("port").and_then(|v| v.as_u64()).unwrap_or(MIXED_PORT as u64),
         sh.state.get("tun").and_then(|v| v.as_bool()).unwrap_or(false)) };
    if core_running(shared) && (new_port != prev_port || new_tun != prev_tun) {
        let _busy = proxy_busy_guard(shared);
        let was_active = shared.lock_runtime().run.desired_proxy();
        if new_port != prev_port && was_active { let _ = set_system_proxy(shared, false); }
        if let Err(e) = reload_core(shared) {
            tx.step("按新端口/TUN 配置重启内核", false, &e);
            let state_rollback = restore_state(shared, &previous_state);
            if let Ok(mut sh) = shared.lock() { sh.runtime.run.tun = prev_tun; }
            let runtime_rollback = if state_rollback.is_ok() { reload_core(shared) } else { Err("状态回滚写盘失败".into()) };
            let (state_ok, runtime_ok) = (state_rollback.is_ok(), runtime_rollback.is_ok());
            let msg = format!("端口/TUN 变化后内核重载失败：{}；状态回滚：{}；运行时回滚：{}；系统代理保持关闭",
                e, state_rollback.err().unwrap_or_else(|| "成功".into()),
                runtime_rollback.err().unwrap_or_else(|| "成功".into()));
            { let mut sh = lock_bg(&shared); sh.runtime.run.mark_proxy_failed(msg.clone()); sh.ui.proxy_cache = None; }
            set_terminal_env(shared, false);
            push_log(shared, &format!("level=error {}", msg));
            let lease_left = shared.lock_runtime().proxy_lease.is_some();
            let compensation = vec![
                TxStep { name: "回滚状态文件到操作前快照".into(), ok: state_ok, note: String::new() },
                TxStep { name: "回滚内核 TUN 运行态标记".into(), ok: true, note: String::new() },
                TxStep { name: "按旧配置重启内核".into(), ok: runtime_ok, note: String::new() },
                TxStep { name: "确认不残留旧端口系统代理租约".into(), ok: !lease_left, note: String::new() },
            ];
            tx.fail("按新端口/TUN 配置重启内核", &msg, compensation, state_ok && runtime_ok && !lease_left);
            return Err(msg);
        }
        tx.step("按新端口/TUN 配置重启内核", true, "");
        if was_active {
            if let Err(e) = reapply_system_proxy(shared) {
                tx.step("按新端口重新接管系统代理", false, &e);
                let state_rollback = restore_state(shared, &previous_state);
                if let Ok(mut sh) = shared.lock() { sh.runtime.run.tun = prev_tun; }
                let runtime_rollback = if state_rollback.is_ok() { reload_core(shared) } else { Err("状态回滚写盘失败，未重载旧配置".into()) };
                let (state_ok, runtime_ok) = (state_rollback.is_ok(), runtime_rollback.is_ok());
                set_terminal_env(shared, false);
                let msg = format!("内核配置已保存但系统代理重新接管失败：{}；状态回滚：{}；运行时回滚：{}；代理保持关闭",
                    e, state_rollback.err().unwrap_or_else(|| "成功".into()),
                    runtime_rollback.err().unwrap_or_else(|| "成功".into()));
                let lease_left = shared.lock_runtime().proxy_lease.is_some();
                let compensation = vec![
                    TxStep { name: "回滚状态文件到操作前快照".into(), ok: state_ok, note: String::new() },
                    TxStep { name: "按旧配置重启内核".into(), ok: runtime_ok, note: String::new() },
                    TxStep { name: "确认不残留新端口系统代理租约".into(), ok: !lease_left, note: String::new() },
                ];
                tx.fail("按新端口重新接管系统代理", &msg, compensation, state_ok && runtime_ok && !lease_left);
                return Err(msg);
            }
            tx.step("按新端口重新接管系统代理", true, "");
            set_terminal_env(shared, true);
        }
        push_log(shared, "内核配置文件已保存，端口/TUN 变化已重启内核生效");
    } else if core_running(shared) {
        if let Err(e) = reload_config_tx(shared) {
            tx.step("按新内核配置热重载", false, &e);
            let state_rollback = restore_state(shared, &previous_state);
            if let Ok(mut sh) = shared.lock() { sh.runtime.run.tun = prev_tun; }
            let runtime_rollback = if state_rollback.is_ok() { reload_config_tx(shared) } else { Err("状态回滚写盘失败".into()) };
            let (state_ok, runtime_ok) = (state_rollback.is_ok(), runtime_rollback.is_ok());
            let msg = format!("内核配置应用失败：{}；状态回滚：{}；运行时回滚：{}",
                e, state_rollback.err().unwrap_or_else(|| "成功".into()),
                runtime_rollback.err().unwrap_or_else(|| "成功".into()));
            let compensation = vec![
                TxStep { name: "回滚状态文件到操作前快照".into(), ok: state_ok, note: String::new() },
                TxStep { name: "按旧配置热重载内核".into(), ok: runtime_ok, note: String::new() },
            ];
            tx.fail("按新内核配置热重载", &msg, compensation, state_ok && runtime_ok);
            return Err(msg);
        }
        tx.step("按新内核配置热重载", true, "");
        push_log(shared, "内核配置文件已保存并热更新");
    } else {
        let (has, active) = { let sh = lock_bg(&shared); (!subs(&sh.state).is_empty(), sh.runtime.run.desired_proxy() || sh.state.get("tun").and_then(|v| v.as_bool()).unwrap_or(false)) };
        if has && active {
            if let Err(e) = ensure_core(shared) { push_log(shared, &format!("level=error 内核启动失败：{}", e)); }
        }
    }
    tx.commit();
    Ok(json!("内核配置文件已保存并热更新（节点/分组/规则仍由订阅生成）"))
}
fn set_autostart(on: bool) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        let dir = home_dir().join("Library/LaunchAgents");
        let plist = dir.join("com.guoyuan.vueclashmimo.gptv1.plist");
        let label = "com.guoyuan.vueclashmimo.gptv1";
        let uid = unsafe { libc::getuid() };
        let target = format!("gui/{}/{}", uid, label);
        let loaded = run_cmd("/bin/launchctl", &["print", &target]).0;
        if on {
            std::fs::create_dir_all(&dir).map_err(|e| format!("创建 LaunchAgents 目录失败：{}", e))?;
            let exe = std::env::current_exe().map_err(|e| format!("获取应用路径失败：{}", e))?;
            let xml = |v: &str| v.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&apos;");
            let content = format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\"><dict><key>Label</key><string>{}</string><key>ProgramArguments</key><array><string>{}</string></array><key>RunAtLoad</key><true/></dict></plist>\n", label, xml(&exe.to_string_lossy()));
            let tmp = plist.with_extension(format!("plist.tmp-{}", std::process::id()));
            let mut opts = std::fs::OpenOptions::new(); opts.write(true).create_new(true);
            use std::io::Write;
            let mut f = opts.open(&tmp).map_err(|e| format!("创建自启动临时文件失败：{}", e))?;
            f.write_all(content.as_bytes()).map_err(|e| format!("写入自启动配置失败：{}", e))?;
            f.sync_all().map_err(|e| format!("同步自启动配置失败：{}", e))?;
            drop(f);
            std::fs::rename(&tmp, &plist).map_err(|e| { let _ = std::fs::remove_file(&tmp); format!("发布自启动配置失败：{}", e) })?;
            if loaded { let (ok, out) = run_cmd("/bin/launchctl", &["bootout", &target]); if !ok { return Err(format!("卸载旧自启动任务失败：{}", out.trim())); } }
            let (ok, out) = run_cmd("/bin/launchctl", &["bootstrap", &format!("gui/{}", uid), &plist.to_string_lossy()]);
            if !ok { return Err(format!("加载自启动任务失败：{}", out.trim())); }
        } else {
            if loaded {
                let (ok, out) = run_cmd("/bin/launchctl", &["bootout", &target]);
                if !ok { return Err(format!("卸载当前自启动任务失败：{}", out.trim())); }
            }
            match std::fs::remove_file(&plist) {
                Ok(()) => {},
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {},
                Err(e) => return Err(format!("删除自启动配置失败：{}", e)),
            }
        }
    }
    Ok(())
}
fn clipboard_write(text: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    let mut cmd = Command::new("pbcopy");
    #[cfg(target_os = "linux")]
    let mut cmd = Command::new("xclip");
    #[cfg(target_os = "linux")]
    cmd.args(["-selection", "clipboard"]);
    #[cfg(target_os = "windows")]
    let mut cmd = Command::new("clip");
    let mut child = cmd.stdin(Stdio::piped()).spawn().map_err(|e| format!("复制失败：{}", e))?;
    if let Some(mut stdin) = child.stdin.take() { let _ = stdin.write_all(text.as_bytes()); }
    child.wait().map_err(|e| e.to_string())?;
    Ok(())
}
fn clipboard_read() -> String {
    #[cfg(target_os = "macos")]
    { run_cmd("pbpaste", &[]).1 }
    #[cfg(target_os = "linux")]
    { run_cmd("xclip", &["-selection", "clipboard", "-o"]).1 }
    #[cfg(target_os = "windows")]
    { run_cmd("powershell", &["-command", "Get-Clipboard"]).1 }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    { String::new() }
}
fn open_path(path: &Path) {
    #[cfg(target_os = "macos")]
    let spawned = Command::new("open").arg(path).spawn();
    #[cfg(target_os = "linux")]
    let spawned = Command::new("xdg-open").arg(path).spawn();
    #[cfg(target_os = "windows")]
    let spawned = Command::new("explorer").arg(path).spawn();
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    let spawned: std::io::Result<std::process::Child> = Err(std::io::Error::new(std::io::ErrorKind::Unsupported, "unsupported platform"));
    // 子进程必须 wait 回收，否则每次打开目录/日志都留一个僵尸进程；
    // spawn 失败（open 不存在等）就静默丢弃，不拖垮调用方
    if let Ok(mut child) = spawned {
        if spawn_named("reap-open", move || { let _ = child.wait(); }).is_err() {
            // 线程创建失败无法再 wait（child 已随闭包丢弃）；open 通常很快退出，最多留短暂僵尸，不影响功能
        }
    }
}

/// 内核 /connections 脱敏映射（纯函数）：只保留连接页需要的字段，
/// chains 取最后一跳为出口节点、rule/rulePayload 说明命中规则；总量透传。
fn sanitize_connections(c: &Value) -> Value {
    let list: Vec<Value> = c.get("connections").and_then(|v| v.as_array()).map(|a| a.iter().map(|x| {
        let m = x.get("metadata").cloned().unwrap_or(json!({}));
        let host = m.get("host").and_then(|v| v.as_str()).filter(|h| !h.is_empty())
            .or_else(|| m.get("destinationIP").and_then(|v| v.as_str())).unwrap_or("");
        json!({
            "id": x.get("id").and_then(|v| v.as_str()).unwrap_or(""),
            "host": host,
            "destinationPort": m.get("destinationPort").and_then(|v| v.as_str()).unwrap_or(""),
            "network": m.get("network").and_then(|v| v.as_str()).unwrap_or(""),
            "type": m.get("type").and_then(|v| v.as_str()).unwrap_or(""),
            "process": m.get("process").and_then(|v| v.as_str()).unwrap_or(""),
            "chains": x.get("chains").cloned().unwrap_or(json!([])),
            "rule": x.get("rule").and_then(|v| v.as_str()).unwrap_or(""),
            "rulePayload": x.get("rulePayload").and_then(|v| v.as_str()).unwrap_or(""),
            "upload": x.get("upload").and_then(|v| v.as_u64()).unwrap_or(0),
            "download": x.get("download").and_then(|v| v.as_u64()).unwrap_or(0),
            "start": x.get("start").and_then(|v| v.as_str()).unwrap_or(""),
        })
    }).collect()).unwrap_or_default();
    json!({"connections": list,
      "downloadTotal": c.get("downloadTotal").and_then(|v| v.as_u64()).unwrap_or(0),
      "uploadTotal": c.get("uploadTotal").and_then(|v| v.as_u64()).unwrap_or(0),
      "coreRunning": true})
}

#[cfg(test)]
mod p1p2_tests {
    use super::*;
    #[test]
    fn setting_effects_table() {
        let old = json!({"port": 47617, "autostart": false, "logLevel": "warning", "subAutoUpdateHours": 24});
        assert_eq!(setting_effects(&json!({"logLevel": "debug"}), &old), vec!["reload-config"]);
        assert_eq!(setting_effects(&json!({"logLevel": "warning"}), &old), Vec::<&str>::new()); // 没变不触发
        assert_eq!(setting_effects(&json!({"port": 47618, "autostart": true}), &old),
                   vec!["reload-core", "reapply-system-proxy", "launch-agent"]);
        // 自动更新间隔只改节奏，绝不重载内核
        assert_eq!(setting_effects(&json!({"subAutoUpdateHours": 6}), &old), vec!["reschedule-sub-auto"]);
        // 多个配置字段只去重出一个 reload-config
        assert_eq!(setting_effects(&json!({"logLevel": "debug", "ipv6": true, "allowLan": true}), &old),
                   vec!["reload-config"]);
    }
    #[test]
    fn connections_sanitized() {
        let c = json!({"downloadTotal": 100, "uploadTotal": 50, "connections": [
            {"id": "a1", "upload": 10, "download": 20, "start": "2026-12-27T00:00:00Z",
             "chains": ["美国01", "PROXY"], "rule": "DomainSuffix", "rulePayload": "google.com",
             "metadata": {"host": "www.google.com", "destinationPort": "443", "network": "tcp",
                          "type": "HTTPS", "process": "Chrome", "sourceIP": "192.168.1.2"}},
            {"id": "b2", "metadata": {"destinationIP": "1.2.3.4", "destinationPort": "53", "network": "udp"}}
        ]});
        let out = sanitize_connections(&c);
        assert_eq!(out["connections"][0]["host"], "www.google.com");
        assert_eq!(out["connections"][0]["chains"][0], "美国01");
        assert!(out["connections"][0].get("sourceIP").is_none()); // 原始 metadata 不透传
        assert_eq!(out["connections"][1]["host"], "1.2.3.4");
        assert_eq!(out["downloadTotal"], 100);
        assert_eq!(sanitize_connections(&json!({}))["connections"].as_array().unwrap().len(), 0);
    }
    #[test]
    fn sub_auto_due_and_usage() {
        let h = 3600 * 1000i64;
        assert!(!sub_auto_due(0, 0, 100 * h, 0)); // 关
        assert!(sub_auto_due(0, 24, 100 * h, 0)); // 无 updatedAt 补一次
        assert!(!sub_auto_due(90 * h, 24, 100 * h, 0));
        assert!(sub_auto_due(70 * h, 24, 100 * h, 0));
        assert!(!sub_auto_due(70 * h, 24, 100 * h, 100 * h - 1000)); // 失败 1 小时内不重试
        let u = parse_subscription_userinfo("upload=100; download=200; total=1000; expire=1893456000");
        assert_eq!(u["used"], 300.0); assert_eq!(u["remaining"], 700.0); assert_eq!(u["expireAt"], 1893456000);
        let bad = parse_subscription_userinfo("upload=-5; download=abc; total=0");
        assert_eq!(bad["used"], 0.0); assert_eq!(bad["remaining"], 0.0);
        let s = sanitize_sub_with(&json!({"id": "x", "used": 300.0, "total": 1000.0, "updatedAt": 1000, "url": "https://x", "raw": "y"}), 24);
        assert_eq!(s["remaining"], 700.0);
        assert_eq!(s["nextAutoUpdateAt"], 1000 + 24 * h);
        assert!(s.get("url").is_none() && s.get("raw").is_none());
    }
}
