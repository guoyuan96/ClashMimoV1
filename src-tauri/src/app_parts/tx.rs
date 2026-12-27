// ---- P0-003/P0-004：外部副作用事务编排、逆序补偿与恢复记录 ----
// 设计：docs/engineering/04_STATE_AND_TRANSACTION_DESIGN.md §2–§6。
// state.json 原子写只保证「期望状态」文件替换的原子性；系统代理 / TUN / 内核 reload / LaunchAgent
// 不在同一个数据库事务里。因此关键写操作建立事务记录并落盘（data_dir/transactions.json，原子写+fsync）：
//   id、操作类型、开始/结束时间、操作前 stateRevision 与状态摘要、操作摘要、已完成步骤、失败步骤、
//   逆序补偿步骤及逐项验证结果、补偿是否完整、恢复时间/恢复步骤。
// 失败路径必须按逆序补偿并回读验证；补偿失败不清标记、状态记 rollback_incomplete，保留诊断上下文，
// 下次启动（或用户点「重试未完成事务」）继续恢复；界面通过 `tx-status` 读取未完成/最近事务。
const TX_FILE_NAME: &str = "transactions.json";
const TX_KEEP_MAX: usize = 40;
const TX_KEEP_MS: i64 = 7 * 24 * 60 * 60 * 1000;
const TX_STEP_NOTE_MAX: usize = 400;
static TX_STORE_LOCK: Mutex<()> = Mutex::new(());

fn tx_file() -> PathBuf { data_dir().join(TX_FILE_NAME) }
fn tx_next_id() -> String {
    static TX_SEQ: AtomicU64 = AtomicU64::new(0);
    format!("tx-{}-{}", now_ms(), TX_SEQ.fetch_add(1, Ordering::SeqCst))
}
// 状态摘要：FNV-1a 64 位（不新增依赖）。只用于诊断判断事务前后状态是否被别的操作改动，不做安全用途。
fn tx_state_digest(state: &Value) -> String {
    let bytes = serde_json::to_vec(state).unwrap_or_default();
    let mut h: u64 = 0xcbf29ce484222325;
    for b in bytes { h ^= b as u64; h = h.wrapping_mul(0x100000001b3); }
    format!("{:016x}", h)
}
fn tx_summary(state: &Value) -> Value {
    json!({
        "port": state.get("port").cloned().unwrap_or(json!(MIXED_PORT)),
        "mode": state.get("mode").cloned().unwrap_or(json!("rule")),
        "tun": state.get("tun").and_then(|v| v.as_bool()).unwrap_or(false),
        "autostart": state.get("autostart").and_then(|v| v.as_bool()).unwrap_or(false),
        "selectedNode": state.get("selectedNode").cloned().unwrap_or(Value::Null),
        "subscriptions": state.get("subscriptions").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0),
    })
}
fn tx_note(s: &str) -> String {
    if s.chars().count() > TX_STEP_NOTE_MAX { s.chars().take(TX_STEP_NOTE_MAX).collect::<String>() + "…" } else { s.to_string() }
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize, PartialEq)]
struct TxStep {
    name: String,
    ok: bool,
    #[serde(default)] note: String,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize, PartialEq)]
struct TxRecord {
    id: String,
    op: String,
    // in_progress | committed | compensated | rollback_incomplete | recovered | recovery_failed | aborted
    #[serde(default)] status: String,
    started_at: i64,
    #[serde(default)] finished_at: i64,
    #[serde(default)] state_revision: u64,
    #[serde(default)] state_digest: String,
    #[serde(default)] summary: Value,
    #[serde(default)] steps: Vec<TxStep>,
    #[serde(default)] failed_step: String,
    #[serde(default)] compensation: Vec<TxStep>,
    #[serde(default)] compensation_ok: bool,
    #[serde(default)] recovered_at: i64,
    #[serde(default)] recovery: Vec<TxStep>,
    #[serde(default)] message: String,
}

fn tx_is_pending(r: &TxRecord) -> bool {
    matches!(r.status.as_str(), "in_progress" | "aborted" | "rollback_incomplete" | "recovery_failed")
}
fn tx_load_at(path: &Path) -> Vec<TxRecord> {
    std::fs::read_to_string(path).ok()
        .and_then(|t| serde_json::from_str::<Vec<TxRecord>>(&t).ok())
        .unwrap_or_default()
}
fn tx_trim(records: &mut Vec<TxRecord>) {
    let now = now_ms();
    // 过期只清已完成记录；未完成事务永远保留（启动恢复/用户重试还要用）
    records.retain(|r| tx_is_pending(r) || now - r.started_at <= TX_KEEP_MS);
    let mut excess = records.len().saturating_sub(TX_KEEP_MAX);
    let mut i = 0;
    while excess > 0 && i < records.len() {
        if !tx_is_pending(&records[i]) { records.remove(i); excess -= 1; } else { i += 1; }
    }
}
fn tx_store_at(path: &Path, records: &[TxRecord]) -> Result<(), String> {
    let mut records = records.to_vec();
    tx_trim(&mut records);
    let val = serde_json::to_value(&records).map_err(|e| format!("序列化事务记录失败：{}", e))?;
    crate::state_store::save_atomic(path, &val)
}
fn tx_update_at<F: FnOnce(&mut Vec<TxRecord>)>(path: &Path, f: F) -> Result<(), String> {
    let _g = TX_STORE_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut records = tx_load_at(path);
    f(&mut records);
    tx_store_at(path, &records)
}
fn tx_begin_at(path: &Path, op: &str, shared: &SharedState) -> TxRun {
    let (rev, digest, summary) = {
        let sh = lock_bg(shared);
        (state_revision_of(&sh.state), tx_state_digest(&sh.state), tx_summary(&sh.state))
    };
    let rec = TxRecord {
        id: tx_next_id(), op: op.to_string(), status: "in_progress".into(), started_at: now_ms(),
        state_revision: rev, state_digest: digest, summary, ..Default::default()
    };
    let id = rec.id.clone();
    // 事务记录是诊断/恢复辅助：写失败不阻断主操作，但必须记入 error.log 让用户知道本次无留痕
    if let Err(e) = tx_update_at(path, |rs| rs.push(rec)) {
        append_error_log(shared, &format!("level=warning 事务记录 {}（{}）写盘失败，本次操作继续但无事务留痕：{}", id, op, e));
    }
    TxRun { path: path.to_path_buf(), id, active: true }
}
fn tx_begin(shared: &SharedState, op: &str) -> TxRun { tx_begin_at(&tx_file(), op, shared) }

struct TxRun {
    path: PathBuf,
    id: String,
    active: bool,
}
impl TxRun {
    fn step(&mut self, name: &str, ok: bool, note: &str) {
        let id = self.id.clone();
        let step = TxStep { name: name.to_string(), ok, note: tx_note(note) };
        let _ = tx_update_at(&self.path, move |rs| {
            if let Some(r) = rs.iter_mut().find(|r| r.id == id) { r.steps.push(step); }
        });
    }
    fn commit(&mut self) {
        let id = self.id.clone();
        let _ = tx_update_at(&self.path, move |rs| {
            if let Some(r) = rs.iter_mut().find(|r| r.id == id) {
                r.status = "committed".into();
                r.finished_at = now_ms();
            }
        });
        self.active = false;
    }
    /// 失败收尾：记录失败步骤、失败原因与逆序补偿结果。补偿不完整保持 rollback_incomplete 待恢复。
    fn fail(&mut self, failed_step: &str, err: &str, compensation: Vec<TxStep>, compensation_ok: bool) {
        let status = if compensation_ok { "compensated" } else { "rollback_incomplete" };
        let id = self.id.clone();
        let failed_step = failed_step.to_string();
        let message = tx_note(err);
        let _ = tx_update_at(&self.path, move |rs| {
            if let Some(r) = rs.iter_mut().find(|r| r.id == id) {
                r.status = status.into();
                r.finished_at = now_ms();
                r.failed_step = failed_step;
                r.message = message;
                r.compensation = compensation;
                r.compensation_ok = compensation_ok;
            }
        });
        self.active = false;
    }
}
impl Drop for TxRun {
    fn drop(&mut self) {
        if !self.active { return; }
        // 未显式 commit/fail 就离开作用域（提前 return / panic）：标记 aborted，下次启动恢复继续处理
        let id = self.id.clone();
        let _ = tx_update_at(&self.path, move |rs| {
            if let Some(r) = rs.iter_mut().find(|r| r.id == id && r.status == "in_progress") {
                r.status = "aborted".into();
                r.finished_at = now_ms();
                r.message = "操作中途返回或 panic，未显式提交/补偿；启动恢复或手动重试将继续处理".into();
            }
        });
    }
}

/// 逆序执行补偿动作并逐项验证（每项结果独立记录）；任何一项失败 overall=false，绝不当成回滚成功。
fn run_tx_compensation<'a>(steps: Vec<(&'a str, Box<dyn FnOnce() -> Result<(), String> + 'a>)>) -> (Vec<TxStep>, bool) {
    let mut out = Vec::new();
    let mut all_ok = true;
    for (name, action) in steps.into_iter().rev() {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(action));
        let (ok, note) = match outcome {
            Ok(Ok(())) => (true, String::new()),
            Ok(Err(e)) => (false, tx_note(&e)),
            Err(p) => (false, format!("补偿动作 panic：{}", panic_payload_text(p.as_ref()))),
        };
        if !ok { all_ok = false; }
        out.push(TxStep { name: name.to_string(), ok, note });
    }
    (out, all_ok)
}

/// 状态已提交但随后的内核/外部调用失败：回滚 State 快照，并（如内核在运行）按旧状态热重载验证；
/// 两项都成功才算补偿完整，否则保持 rollback_incomplete 待恢复。返回的错误文案由调用方继续向上返回。
fn tx_fail_and_rollback(shared: &SharedState, tx: &mut TxRun, previous_state: &Value, failed_step: &str, err: &str, runtime_reload: bool) {
    let state_ok = restore_state(shared, previous_state).is_ok();
    let mut comp = vec![TxStep { name: "回滚状态文件到操作前快照".into(), ok: state_ok, note: String::new() }];
    let runtime_ok = if runtime_reload {
        let r = if state_ok { reload_core(shared) } else { Err("状态回滚失败，未重载旧配置".into()) };
        let ok = r.is_ok();
        comp.push(TxStep { name: "按旧配置热重载内核".into(), ok, note: r.err().map(|e| tx_note(&e)).unwrap_or_default() });
        ok
    } else { true };
    tx.fail(failed_step, err, comp, state_ok && runtime_ok);
}

/// P0-004：状态已落盘后的内核热重载事务收尾（订阅导入/刷新/删除等共用）。
/// 成功：记步骤并提交；失败：先把状态回滚到 previous_state 再按旧配置热重载并逐项验证，
/// 两项都成功才算补偿完整；否则保持 rollback_incomplete 由启动恢复/手动重试继续处理。
fn tx_commit_and_reload(shared: &SharedState, tx: &mut TxRun, previous_state: &Value, what: &str) -> Result<(), String> {
    match reload_core(shared) {
        Ok(()) => { tx.step(what, true, ""); tx.commit(); Ok(()) }
        Err(e) => {
            tx.step(what, false, &e);
            let state_rollback = restore_state(shared, previous_state);
            let runtime_rollback = if state_rollback.is_ok() { reload_core(shared) } else { Err("状态回滚失败，未重载旧配置".into()) };
            let (state_ok, runtime_ok) = (state_rollback.is_ok(), runtime_rollback.is_ok());
            let msg = format!("{}失败：{}；状态回滚：{}；旧配置恢复：{}", what, e,
                state_rollback.err().unwrap_or_else(|| "成功".into()),
                runtime_rollback.err().unwrap_or_else(|| "成功".into()));
            let compensation = vec![
                TxStep { name: "回滚状态文件到操作前快照".into(), ok: state_ok, note: String::new() },
                TxStep { name: "按旧配置热重载内核".into(), ok: runtime_ok, note: String::new() },
            ];
            tx.fail(what, &msg, compensation, state_ok && runtime_ok);
            Err(msg)
        }
    }
}

/// 运行期只读检查：当前是否存在本软件 198.20.0.1 utun 的 IPv4 覆盖或 IPv6 分流（用于验证 TUN 已撤销）。
fn tun_runtime_taken_over() -> Option<String> {
    let (_, ifc) = run_cmd("/sbin/ifconfig", &[]);
    let iface = own_tun_iface(&ifc)?;
    let (_, ns) = run_cmd("/usr/sbin/netstat", &["-rn", "-f", "inet"]);
    let (_, rt) = run_cmd("/sbin/route", &["-n", "get", "8.8.8.8"]);
    if tun_takeover_iface(&ifc, &ns, &rt).as_deref() == Some(iface.as_str()) { return Some(iface); }
    let (_, ns6) = run_cmd("/usr/sbin/netstat", &["-rn", "-f", "inet6"]);
    let (_, rt6) = run_cmd("/sbin/route", &["-n", "get", "2001:4860:4860::8888"]);
    if tun_ipv6_routes_on_iface(&ns6, &rt6, &iface) { return Some(format!("{} (IPv6)", iface)); }
    None
}

fn tx_steps_brief(steps: &[TxStep]) -> String {
    steps.iter().map(|s| if s.ok { format!("{}✓", s.name) } else { format!("{}✗({})", s.name, s.note) })
        .collect::<Vec<_>>().join(" → ")
}

/// 按事务类型执行恢复/补偿并验证。返回 Ok(恢复步骤) 才允许清除未完成标记；Err 保留记录。
fn tx_recover_one(shared: &SharedState, rec: &TxRecord) -> Result<Vec<TxStep>, String> {
    match rec.op.as_str() {
        "open-proxy" | "close-proxy" => {
            let mut steps = Vec::new();
            let lease = shared.lock_runtime().proxy_lease.clone();
            if lease.is_some() {
                let msg = set_system_proxy(shared, false)?;
                steps.push(TxStep { name: "释放本软件系统代理租约".into(), ok: true, note: tx_note(&msg) });
            }
            if shared.lock_runtime().proxy_lease.is_some() {
                return Err("恢复后仍持有系统代理租约（可能权限不足或被其他软件改回）".into());
            }
            let env = set_terminal_env(shared, false);
            steps.push(TxStep { name: "清理终端代理注入".into(), ok: true, note: tx_note(&env) });
            {
                let mut sh = lock_bg(shared);
                sh.runtime.run.mark_proxy_off();
                sh.ui.proxy_cache = None;
            }
            if steps.is_empty() {
                steps.push(TxStep { name: "无系统代理租约残留，状态置为已关闭".into(), ok: true, note: String::new() });
            }
            Ok(steps)
        }
        "tun-toggle" => {
            let want_tun = lock_bg(shared).state.get("tun").and_then(|v| v.as_bool()).unwrap_or(false);
            if !core_running(shared) {
                return Ok(vec![TxStep { name: "内核未运行，TUN 意愿在下次内核启动时按 state 应用".into(), ok: true, note: String::new() }]);
            }
            if want_tun {
                match verify_tun_takeover(shared) {
                    Ok(iface) => Ok(vec![TxStep { name: "确认 TUN 已接管数据面".into(), ok: true, note: tx_note(&iface) }]),
                    Err(e) => {
                        // 期望开但未接管：回滚为关闭并热重载，绝不留「界面显示开但没接管」
                        {
                            let mut sh = lock_bg(shared);
                            if let Some(o) = sh.state.as_object_mut() { o.insert("tun".into(), json!(false)); }
                            sh.runtime.run.tun = false;
                            commit_state_guard(shared, sh)?;
                        }
                        reload_config_tx(shared)?;
                        Ok(vec![TxStep { name: "TUN 未能确认接管，已回滚为关闭并重载配置".into(), ok: true, note: tx_note(&e) }])
                    }
                }
            } else {
                if tun_runtime_taken_over().is_none() {
                    return Ok(vec![TxStep { name: "确认 TUN 虚拟网卡/分流路由已撤销".into(), ok: true, note: String::new() }]);
                }
                reload_config_tx(shared)?;
                let mut cleared = false;
                for _ in 0..10 {
                    if tun_runtime_taken_over().is_none() { cleared = true; break; }
                    std::thread::sleep(Duration::from_millis(150));
                }
                if !cleared { return Err("TUN 期望关闭但虚拟网卡/分流路由仍在（残留，需下次启动或手动处理）".into()); }
                Ok(vec![TxStep { name: "热重载后确认 TUN 虚拟网卡/分流路由已撤销".into(), ok: true, note: String::new() }])
            }
        }
        "settings" | "kernel-config" | "global-extend" | "sub-update" | "core-start"
        | "mode" | "select-proxy" | "select-node" | "rule-add" | "rule-delete" | "rule-restore" => {
            let mut steps = Vec::new();
            if core_running(shared) {
                reload_core(shared).map_err(|e| format!("按当前 state 热重载内核失败：{}", e))?;
                steps.push(TxStep { name: "按当前 state 热重载内核配置".into(), ok: true, note: String::new() });
            } else {
                steps.push(TxStep { name: "内核未运行，跳过重载".into(), ok: true, note: String::new() });
            }
            let (want_proxy, lease_none) = { let sh = lock_bg(shared); (sh.runtime.run.desired_proxy(), sh.runtime.proxy_lease.is_none()) };
            if want_proxy && lease_none {
                reapply_system_proxy(shared)?;
                steps.push(TxStep { name: "重新接管系统代理并回读验证".into(), ok: true, note: String::new() });
            }
            Ok(steps)
        }
        "autostart" => {
            let on = lock_bg(shared).state.get("autostart").and_then(|v| v.as_bool()).unwrap_or(false);
            set_autostart(on)?;
            Ok(vec![TxStep { name: format!("按当前 state 同步开机自启（{}）", if on { "开" } else { "关" }), ok: true, note: String::new() }])
        }
        other => Err(format!("未知事务类型 {}，保留记录等待人工处理", other)),
    }
}

/// 检查并恢复所有未完成事务（启动时与用户手动重试共用）。逐条记录恢复结果并写日志；
/// 恢复失败的记录保持未完成（recovery_failed）并继续暴露在 tx-status，绝不伪装成功。
fn recover_pending_transactions(shared: &SharedState) -> Value {
    recover_pending_transactions_at(&tx_file(), shared)
}
fn recover_pending_transactions_at(path: &Path, shared: &SharedState) -> Value {
    // 仅真实事务文件才写真实日志文件；临时路径（单测/诊断）不污染 data_dir/logs
    let log_to_disk = path == tx_file();
    let records = tx_load_at(path);
    let pending: Vec<TxRecord> = records.into_iter().filter(|r| tx_is_pending(r)).collect();
    let (mut recovered, mut failed) = (Vec::new(), Vec::new());
    for rec in pending {
        let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| tx_recover_one(shared, &rec)));
        match outcome {
            Ok(Ok(steps)) => {
                let note = tx_steps_brief(&steps);
                let id = rec.id.clone();
                let _ = tx_update_at(path, move |rs| {
                    if let Some(r) = rs.iter_mut().find(|r| r.id == id) {
                        r.status = "recovered".into();
                        r.recovered_at = now_ms();
                        r.recovery = steps;
                        r.message = "恢复完成".into();
                    }
                });
                if log_to_disk { push_log(shared, &format!("未完成事务 {}（{}）已恢复：{}", rec.id, rec.op, note)); }
                recovered.push(json!({"id": rec.id, "op": rec.op}));
            }
            Ok(Err(e)) => {
                let id = rec.id.clone();
                let msg = tx_note(&e);
                let _ = tx_update_at(path, move |rs| {
                    if let Some(r) = rs.iter_mut().find(|r| r.id == id) {
                        r.status = "recovery_failed".into();
                        r.recovered_at = now_ms();
                        r.message = msg;
                    }
                });
                if log_to_disk { push_log(shared, &format!("level=error 未完成事务 {}（{}）恢复失败，记录保留待下次启动或手动重试：{}", rec.id, rec.op, e)); }
                failed.push(json!({"id": rec.id, "op": rec.op, "error": e}));
            }
            Err(p) => {
                let msg = format!("恢复事务 {} 时内部异常（panic）：{}", rec.id, panic_payload_text(p.as_ref()));
                let id = rec.id.clone();
                let note = tx_note(&msg);
                let _ = tx_update_at(path, move |rs| {
                    if let Some(r) = rs.iter_mut().find(|r| r.id == id) {
                        r.status = "recovery_failed".into();
                        r.recovered_at = now_ms();
                        r.message = note;
                    }
                });
                if log_to_disk { push_log(shared, &format!("level=error {}", msg)); }
                failed.push(json!({"id": rec.id, "op": rec.op, "error": msg}));
            }
        }
    }
    let pending = tx_load_at(path).iter().filter(|r| tx_is_pending(r)).count();
    json!({"recovered": recovered, "failed": failed, "pending": pending})
}

fn tx_record_view(r: &TxRecord) -> Value {
    json!({
        "id": r.id, "op": r.op, "status": r.status, "startedAt": r.started_at, "finishedAt": r.finished_at,
        "stateRevision": r.state_revision, "stateDigest": r.state_digest, "summary": r.summary,
        "steps": r.steps, "failedStep": r.failed_step, "compensation": r.compensation,
        "compensationOk": r.compensation_ok, "recoveredAt": r.recovered_at, "recovery": r.recovery,
        "message": r.message,
    })
}
/// 只读事务状态（`tx-status`）：未完成事务（启动需恢复/待重试）与最近记录。
fn tx_status_value() -> Value {
    let records = tx_load_at(&tx_file());
    let pending: Vec<Value> = records.iter().filter(|r| tx_is_pending(r)).map(tx_record_view).collect();
    let recent: Vec<Value> = records.iter().rev().take(10).map(tx_record_view).collect();
    json!({"file": tx_file().to_string_lossy(), "pendingCount": pending.len(), "pending": pending, "recent": recent})
}
