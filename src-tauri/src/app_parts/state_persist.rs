fn default_state() -> Value {
    json!({"port":MIXED_PORT,"ignoredAlerts":[],"mode":"rule","customRules":[],"disabledRules":[],"selectedGroup":null,
      "selectedNode":"全球智能","forcedProxyApps":[],"subscriptions":[],"currentSubId":null,"autostart":false,
      "tun":false,"tunSettings":{"stack":"mixed","dnsMode":"hijack","device":"utun","autoRoute":true,"strictRoute":false,"autoDetectInterface":true,"dnsHijack":"any:53","mtu":1500},"allowLan":false,"logLevel":"warning","dnsOverride":"","ipv6":false,"subAutoUpdateHours":24})
}
// state.json 原子写（2026-12-23 扫描修复）：先写唯一临时文件并 fsync 再原子 rename，旧文件留一份
// state.json.bak；崩溃/断电不会留下半截 JSON 丢全部订阅与设置（恢复逻辑会优先用 .bak）。
static STATE_SAVE_LOCK: Mutex<()> = Mutex::new(());
// P0-003: stateRevision 单调写入代次。每次落盘（IPC 提交 / 候选提交 / 回滚恢复 / 后台写盘）都 +1，
// 用于日志与诊断判断快照新旧、发现异常回退；旧状态文件缺字段时在 migrate_state 里补 0。
const STATE_REVISION_KEY: &str = "stateRevision";
fn state_revision_of(state: &Value) -> u64 {
    state.get(STATE_REVISION_KEY).and_then(|v| v.as_u64()).unwrap_or(0)
}
fn bump_state_revision(state: &mut Value) -> u64 {
    let next = state_revision_of(state).saturating_add(1).max(1);
    if let Some(o) = state.as_object_mut() { o.insert(STATE_REVISION_KEY.into(), json!(next)); }
    next
}
fn save_state(state: &Value) -> Result<(), String> {
    let _guard = STATE_SAVE_LOCK.lock().map_err(|_| "状态保存锁已中毒".to_string())?;
    crate::state_store::save_atomic(&state_file(), state)
}
fn log_state_persist_error(error: &str, context: &str) {
    append_log_line(&error_log_file(),
        &format!("{} [error] state persistence failure [{}]: {}", chrono::Utc::now().to_rfc3339(), context, error));
}
/// P0-001/P0-003：后台/自动路径（TUN 回滚、TUN 学习、自动换节点、互斥让出关 TUN、种子订阅下载）
/// 已在锁内改好 state 后调用：先释放 Shared 锁，再在 STATE_SAVE_LOCK 内取「当前最新内存快照」写盘。
/// 不能先克隆再放锁：克隆与写盘之间若有 IPC 命令提交了新状态，旧快照后写会把新状态从磁盘覆盖掉（丢更新）。
/// 锁序与 commit_state_guard 一致：STATE_SAVE_LOCK → Shared。
fn persist_after_unlock(shared: &SharedState, sh: SharedGuard<'_>, context: &str) {
    persist_after_unlock_at(&state_file(), shared, sh, context);
}
fn persist_after_unlock_at(path: &Path, shared: &SharedState, sh: SharedGuard<'_>, context: &str) {
    drop(sh);
    let _save_guard = match STATE_SAVE_LOCK.lock() {
        Ok(g) => g,
        Err(poisoned) => {
            log_state_persist_error("状态保存锁已中毒，绕过保存锁继续写盘", context);
            poisoned.into_inner()
        }
    };
    let snapshot = {
        let mut guard = lock_bg(shared);
        bump_state_revision(&mut guard.state);
        guard.state.clone()
    };
    if let Err(error) = crate::state_store::save_atomic(path, &snapshot) {
        log_state_persist_error(&error, context);
    }
}
/// P1-003：同一条订阅链接同一时刻只允许一个下载/刷新在途（并发重复点击时直接返回明确冲突，不重复下载、不互相覆盖结果）。
/// 按 URL 去重而不是按订阅 id：import-sub（同 URL 更新已有订阅）与 refresh-sub 也互斥。
static SUB_DOWNLOAD_INFLIGHT: Mutex<Option<std::collections::HashSet<String>>> = Mutex::new(None);
struct SubDownloadGuard(String);
impl SubDownloadGuard {
    fn acquire(url: &str, what: &str) -> Result<Self, String> {
        let mut g = SUB_DOWNLOAD_INFLIGHT.lock().unwrap_or_else(|e| e.into_inner());
        let set = g.get_or_insert_with(std::collections::HashSet::new);
        if !set.insert(url.to_string()) {
            return Err(format!("{}正在进行中，请等当前操作完成后再试（未重复提交）", what));
        }
        Ok(SubDownloadGuard(url.to_string()))
    }
}
impl Drop for SubDownloadGuard {
    fn drop(&mut self) {
        let mut g = SUB_DOWNLOAD_INFLIGHT.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(set) = g.as_mut() { set.remove(&self.0); }
    }
}
#[allow(dead_code)] // 保留原接口（Node 契约测试断言此签名）；实际调用统一走 state_file_matches_at
fn state_file_matches(expected: &Value) -> bool { state_file_matches_at(&state_file(), expected) }
fn state_file_matches_at(path: &Path, expected: &Value) -> bool {
    // 磁盘上订阅 URL 是 urlEnc 密文：解密后再与内存明文快照比对
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::read(path).ok()
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .map(|mut actual| {
            crate::security::decrypt_state_urls(&mut actual, dir);
            actual == *expected
        }).unwrap_or(false)
}
// P0-001 锁顺序：STATE_SAVE_LOCK → Shared（save_state 只取前者；commit_state_guard 先取前者再短暂取后者读快照）。
// restore_state 同样先取 STATE_SAVE_LOCK 再取 Shared，避免与 commit_state_guard 反向加锁死锁。
fn restore_state(shared: &SharedState, previous: &Value) -> Result<(), String> {
    restore_state_at(&state_file(), shared, previous)
}
/// 可指定状态文件路径的恢复实现（单测用临时路径，避免碰真实数据目录）。
fn restore_state_at(path: &Path, shared: &SharedState, previous: &Value) -> Result<(), String> {
    let _save_guard = STATE_SAVE_LOCK.lock().map_err(|_| "状态保存锁已中毒".to_string())?;
    let mut sh = shared.lock().map_err(|_| "状态锁已中毒，无法恢复".to_string())?;
    // 回滚也取 max(当前内存, 回滚目标) + 1：revision 只增不减，旧快照里的 revision 不能把代次拉回去
    let next_rev = state_revision_of(&sh.state).max(state_revision_of(previous)).saturating_add(1);
    let mut restored = previous.clone();
    if let Some(o) = restored.as_object_mut() { o.insert(STATE_REVISION_KEY.into(), json!(next_rev)); }
    if let Err(write_error) = crate::state_store::save_atomic(path, &restored) {
        // 原子保存失败意味着 rename 未提交；如果磁盘本来就是旧快照，仍可安全恢复内存（与磁盘保持一致）。
        if !state_file_matches_at(path, previous) {
            return Err(format!("恢复状态写盘失败，磁盘状态也不是原快照：{}", write_error));
        }
        sh.state = previous.clone();
        return Ok(());
    }
    sh.state = restored;
    Ok(())
}
/// P0-001：把锁内刚修改的状态提交到磁盘，并释放 Shared 锁后再 fsync/rename。
/// 加锁顺序 STATE_SAVE_LOCK → Shared：先拿保存锁，再取一次“当前最新内存状态”快照后立即放锁，
/// 因此并发命令的修改会合并进最终落盘（不会用旧快照覆盖新状态），磁盘 IO 也不占着 Shared 锁阻塞 UI/看门狗。
fn commit_state_guard(shared: &SharedState, sh: SharedGuard<'_>) -> Result<(), String> {
    drop(sh);
    let _save_guard = STATE_SAVE_LOCK.lock().map_err(|_| "状态保存锁已中毒".to_string())?;
    let snapshot = {
        let mut guard = shared.lock().map_err(|_| "状态锁已中毒，取消提交".to_string())?;
        bump_state_revision(&mut guard.state);
        guard.state.clone()
    };
    crate::state_store::save_atomic(&state_file(), &snapshot)
        .map_err(|e| format!("保存状态失败，操作未确认成功：{}", e))
}
/// P0-001：乐观并发提交候选状态：持 STATE_SAVE_LOCK 期间校验内存仍是 expected，
/// 先更新内存（让后续读立即看到新值）、放开 Shared 锁后写盘；写盘失败且内存未被再次改动时回滚内存。
fn commit_candidate_state(shared: &SharedState, expected: &Value, next: Value) -> Result<(), String> {
    commit_candidate_state_at(&state_file(), shared, expected, next)
}
/// 便于测试指定状态文件路径（避免单元测试碰真实数据目录）。
fn commit_candidate_state_at(path: &Path, shared: &SharedState, expected: &Value, next: Value) -> Result<(), String> {
    let mut next = next;
    bump_state_revision(&mut next);
    let _save_guard = STATE_SAVE_LOCK.lock().map_err(|_| "状态保存锁已中毒".to_string())?;
    {
        let mut sh = shared.lock().map_err(|_| "状态锁已中毒，未保存".to_string())?;
        if sh.state != *expected { return Err("保存期间状态已被其他操作修改，本次未保存，请重试".into()); }
        sh.state = next.clone();
    }
    if let Err(e) = crate::state_store::save_atomic(path, &next) {
        let mut sh = lock_bg(shared);
        if sh.state == next { sh.state = expected.clone(); }
        return Err(format!("保存状态失败，操作未确认成功：{}", e));
    }
    Ok(())
}
fn migrate_state(state: &mut Value) {
    let o = match state.as_object_mut() { Some(o) => o, None => return };
    if o.get(STATE_REVISION_KEY).and_then(|v| v.as_u64()).is_none() { o.insert(STATE_REVISION_KEY.into(), json!(0)); }
    let port = o.get("port").and_then(|v| v.as_u64()).unwrap_or(0) as u16;
    if port == 0 || AVOID_PORTS.contains(&port) || (44618..=44637).contains(&port) || (45618..=45637).contains(&port) || (IP_CHECK_START..=IP_CHECK_END).contains(&port) { o.insert("port".into(), json!(MIXED_PORT)); }
    for k in ["ignoredAlerts", "customRules", "disabledRules", "forcedProxyApps", "subscriptions"] {
        if !o.get(k).map(|v| v.is_array()).unwrap_or(false) { o.insert(k.into(), json!([])); }
    }
    if o.get("selectedNode").and_then(|v| v.as_str()).unwrap_or("").is_empty() { o.insert("selectedNode".into(), json!("全球智能")); }
    if !["debug","info","warning","error"].contains(&o.get("logLevel").and_then(|v| v.as_str()).unwrap_or("")) {
        o.insert("logLevel".into(), json!("warning"));
    }
    // 订阅自动更新间隔（小时）：0=关，默认 24，合法 0 或 1..=168；旧状态缺字段补默认，坏值回落默认
    match o.get("subAutoUpdateHours").and_then(|v| v.as_u64()) {
        Some(h) if h == 0 || (1..=168).contains(&h) => {}
        _ => { o.insert("subAutoUpdateHours".into(), json!(24)); }
    }
    if !o.get("tunSettings").map(|v| v.is_object()).unwrap_or(false) { o.insert("tunSettings".into(), json!({"stack":"mixed","dnsMode":"hijack","device":"utun","autoRoute":true,"strictRoute":false,"autoDetectInterface":true,"dnsHijack":"any:53","mtu":1500})); }
    // 旧版状态迁移：只补过一次默认标记；mode 缺失/非法才回落 rule，绝不能把用户已明确选择的
    // global/direct 在升级首启时重置成 rule（旧写法无条件插 mode=rule，把用户选择冲掉）。
    let mode_valid = matches!(o.get("mode").and_then(|v| v.as_str()), Some("rule" | "global" | "direct"));
    if !mode_valid { o.insert("mode".into(), json!("rule")); }
    if o.get("ruleDefaultApplied").and_then(|v| v.as_bool()) != Some(true) {
        o.insert("ruleDefaultApplied".into(), json!(true));
    }
    // 旧版单订阅迁移
    if let Some(old) = o.get("subscription").cloned() {
        if old.get("raw").is_some() {
            let mut item = old.as_object().cloned().unwrap_or_default();
            item.entry("id".to_string()).or_insert_with(|| json!(format!("sub-{}", now_ms())));
            item.entry("name".to_string()).or_insert_with(|| json!("我的订阅"));
            let url = item.get("url").cloned();
            let list = o.get_mut("subscriptions").and_then(|v| v.as_array_mut()).unwrap();
            if !list.iter().any(|s| s.get("url") == url.as_ref()) {
                let id = item.get("id").cloned();
                list.push(Value::Object(item));
                if o.get("currentSubId").map(|v| v.is_null()).unwrap_or(true) { o.insert("currentSubId".into(), id.unwrap_or(Value::Null)); }
            }
        }
    }
    o.remove("subscription");
    // 补协议构成 + 订阅名去冲突
    let mut names: Vec<String> = Vec::new();
    if let Some(list) = o.get_mut("subscriptions").and_then(|v| v.as_array_mut()) {
        for s in list.iter_mut() {
            if s.get("types").is_none() {
                if let Some(doc) = parse_subscription(s) {
                    let proxies = doc.get("proxies").and_then(|v| v.as_array()).cloned().unwrap_or_default();
                    if let Some(so) = s.as_object_mut() { so.insert("types".into(), count_types(&proxies)); }
                }
            }
            let mut name = s.get("name").and_then(|v| v.as_str()).unwrap_or("订阅").to_string();
            if RESERVED.contains(&name.as_str()) { name.push_str("订阅"); }
            while names.contains(&name) { name.push('·'); }
            names.push(name.clone());
            if let Some(so) = s.as_object_mut() { so.insert("name".into(), json!(name)); }
        }
    }
    let cur_ok = {
        let cur = o.get("currentSubId").and_then(|v| v.as_str()).unwrap_or("").to_string();
        o.get("subscriptions").and_then(|v| v.as_array()).map(|l| l.iter().any(|s| s.get("id").and_then(|v| v.as_str()) == Some(cur.as_str()))).unwrap_or(false)
    };
    if !cur_ok {
        let first = o.get("subscriptions").and_then(|v| v.as_array()).and_then(|l| l.first()).and_then(|s| s.get("id")).cloned().unwrap_or(Value::Null);
        o.insert("currentSubId".into(), first);
    }
}
// 身份隔离：首次启动不读取现有 V1/V2 数据目录，不复制订阅或设置。
/// 读 state 文件并把 urlEnc 解密回内存明文 url；解密失败逐条带回错误
/// （密文保留在 state 里，不删数据）。旧明文 url 原样读入，
/// load_state_recover 写回时由 save_atomic 自动加密迁移。
fn read_state_file(p: &Path) -> Option<(Value, Vec<String>)> {
    let mut v = std::fs::read_to_string(p).ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .filter(|v| v.is_object())?;
    let dir = p.parent().unwrap_or_else(|| Path::new("."));
    let errors = crate::security::decrypt_state_urls(&mut v, dir);
    Some((v, errors))
}
fn load_state_recover() -> (Value, Vec<String>) {
    let mut recovered = Vec::new();
    let mut keep_disk = false;
    let mut state = default_state();
    let src = state_file();
    let bak = src.with_extension("json.bak");
    let mut had_plaintext_url = false;
    match std::fs::read_to_string(&src) {
        Ok(text) => match serde_json::from_str::<Value>(&text) {
            Ok(mut st) if st.is_object() => {
                had_plaintext_url = crate::security::has_plaintext_sub_url(&st);
                recovered.extend(crate::security::decrypt_state_urls(&mut st, &data_dir()));
                state = st;
            }
            _ => {
                // 主文件半截/损坏：优先用上一次原子写留下的 state.json.bak 恢复，恢复不了才重置默认
                // （损坏文件先另存，绝不静默覆盖丢掉用户订阅与设置）
                let bad = src.with_extension(format!("json.corrupt-{}", std::process::id()));
                if let Some((st, errs)) = read_state_file(&bak) {
                    recovered.extend(errs);
                    let _ = std::fs::copy(&src, &bad);
                    #[cfg(unix)] {
                        use std::os::unix::fs::PermissionsExt;
                        let _ = std::fs::set_permissions(&bad, std::fs::Permissions::from_mode(0o600));
                    }
                    recovered.push(format!("state.json 损坏无法解析，已从备份 {} 恢复（损坏文件已另存 {}）", bak.display(), bad.display()));
                    state = st;
                } else {
                    let note = match std::fs::copy(&src, &bad) {
                        Ok(_) => {
                            #[cfg(unix)] {
                                use std::os::unix::fs::PermissionsExt;
                                let _ = std::fs::set_permissions(&bad, std::fs::Permissions::from_mode(0o600));
                            }
                            format!("state.json 损坏无法解析且无可用备份，已备份到 {} 并重置为默认配置", bad.display())
                        }
                        Err(_) => "state.json 损坏无法解析且无可用备份，且备份失败，已重置为默认配置".to_string(),
                    };
                    recovered.push(note);
                }
            }
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            // 主文件缺失但 .bak 在（异常断电/rename 前）→ 从备份恢复，不当作首次启动去重置
            if let Some((st, errs)) = read_state_file(&bak) {
                recovered.extend(errs);
                recovered.push(format!("state.json 缺失，已从备份 {} 恢复", bak.display()));
                state = st;
            } else {
                // 首次启动保持空订阅，由用户在本应用内导入。
            }
        }
        Err(e) => {
            // 权限/IO 读不了：有备份先用备份，尽量不重置
            if let Some((st, errs)) = read_state_file(&bak) {
                recovered.extend(errs);
                recovered.push(format!("state.json 读取失败（{}），已从备份 {} 恢复", e, bak.display()));
                state = st;
            } else {
                keep_disk = true; // 只读失败（非损坏）：别用默认值覆盖用户原文件
                recovered.push(format!("state.json 读取失败（{}），已用默认配置继续（原文件未覆盖）", e));
            }
        }
    }
    let mut merged = default_state();
    if let (Some(m), Some(s)) = (merged.as_object_mut(), state.as_object()) {
        for (k, v) in s { m.insert(k.clone(), v.clone()); }
    }
    migrate_state(&mut merged);
    if !keep_disk {
        bump_state_revision(&mut merged);
        match save_state(&merged) {
            Ok(()) => {
                if had_plaintext_url {
                    recovered.push("旧版明文订阅链接已加密迁移（state.json 里改为 urlEnc 密文，密钥在数据目录 state-key.bin）".into());
                }
            }
            Err(e) => recovered.push(format!("状态恢复后写回失败：{}", e)),
        }
    }
    // 备份里若还留着迁移前明文（主文件损坏/缺失时 .bak 没被写回覆盖），原地加密
    match crate::state_store::scrub_plaintext_state_file(&bak) {
        Ok(true) => recovered.push("state.json.bak 里的明文订阅链接已加密迁移".into()),
        Ok(false) => {}
        Err(e) => recovered.push(format!("level=warning {}", e)),
    }
    (merged, recovered)
}

