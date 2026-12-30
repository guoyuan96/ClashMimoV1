fn delay_one_result(name: &str, timeout: u64) -> Result<u64, String> {
    let path = format!("/proxies/{}/delay?url={}&timeout={}", url_encode(name), url_encode("https://www.gstatic.com/generate_204"), timeout);
    // 传输层失败（内核未起/端口冲突/内核中途退出）是基础设施错误，不是节点 Timeout
    let (status, body) = http_local_status("GET", &path, None, 8000)
        .map_err(|e| format!("测速时内核接口失败（{}），未记 Timeout", e))?;
    classify_delay_response(status, &body)
}
// 返回（真结果表，基础设施失败清单）：失败节点不进结果表，界面就不会写 delay/记 Timeout/隐藏
// P0-005：工作线程统一命名创建；创建失败/线程 panic 都进基础设施失败清单（不写 delay、不隐藏节点），
// join 结果不再无条件丢弃。
fn delay_all(names: Vec<String>) -> (Value, Vec<String>) {
    // 并发上限 48
    let out = Arc::new(Mutex::new(Map::new()));
    let infra = Arc::new(Mutex::new(Vec::<String>::new()));
    let idx = Arc::new(AtomicU64::new(0));
    let names = Arc::new(names);
    let mut handles = Vec::new();
    let mut spawn_fail: Option<String> = None;
    for n in 0..48.min(names.len()) {
        let (out, infra, idx, names) = (out.clone(), infra.clone(), idx.clone(), names.clone());
        let worker = move || loop {
            let i = idx.fetch_add(1, Ordering::SeqCst) as usize;
            if i >= names.len() { break; }
            match delay_one_result(&names[i], 3000) {
                Ok(d) => { out.lock().unwrap_or_else(|e| e.into_inner()).insert(names[i].clone(), json!(d)); }
                Err(e) => { infra.lock().unwrap_or_else(|e| e.into_inner()).push(format!("{}：{}", names[i], e)); }
            }
        };
        match spawn_named_value(&format!("delay-worker-{}", n), worker) {
            Ok(h) => handles.push(h),
            Err(e) => { spawn_fail = Some(format!("测速工作线程创建失败（第 {} 个），其余节点未测速：{}", n, e)); break; }
        }
    }
    let mut panicked = 0usize;
    for h in handles { if h.join().is_err() { panicked += 1; } }
    let map = Arc::try_unwrap(out).map(|m| m.into_inner().unwrap_or_else(|e| e.into_inner())).unwrap_or_default();
    let mut errs = Arc::try_unwrap(infra).map(|m| m.into_inner().unwrap_or_else(|e| e.into_inner())).unwrap_or_default();
    if let Some(e) = spawn_fail { errs.push(e); }
    if panicked > 0 { errs.push(format!("{} 个测速工作线程异常退出（panic），这些线程未测完的节点未记 Timeout", panicked)); }
    (Value::Object(map), errs)
}
fn pick_fastest_alive_excluding(shared: &SharedState, exclude: &str) -> Option<(String, u64)> {
    let p = core_api("GET", "/proxies", None).ok()?;
    let proxies = p.get("proxies")?.as_object()?.clone();
    let names: Vec<String> = proxies.values()
        .filter(|x| x.get("all").is_none())
        .filter_map(|x| x.get("name").and_then(|v| v.as_str()).map(|s| s.to_string()))
        .filter(|n| !is_builtin_proxy_name(n) && !is_quota_placeholder_name(n) && n.as_str() != exclude).collect();
    if names.is_empty() { return None; }
    let (delays, _infra) = delay_all(names); // 基础设施失败的节点不在表里，不会被误选/误判
    let mut alive: Vec<(String, u64)> = delays.as_object().map(|o| o.iter()
        .filter_map(|(k, v)| v.as_u64().filter(|d| *d > 0).map(|d| (k.clone(), d))).collect()).unwrap_or_default();
    alive.sort_by(|a, b| is_us_node(&b.0).cmp(&is_us_node(&a.0)).then(a.1.cmp(&b.1)));
    let (name, delay) = alive.into_iter().next()?;
    let sub_names: Vec<String> = { let sh = lock_bg(shared); subs(&sh.state).iter().filter_map(|s| s.get("name").and_then(|v| v.as_str()).map(|x| x.to_string())).collect() };
    // P0-009：内核 API 结果逐个核验，不再 let _ = 静默吞错；失败写 error.log 且不落盘假状态
    let mut api_errors: Vec<String> = Vec::new();
    for g in proxies.values() {
        let all: Vec<String> = g.get("all").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
        if all.contains(&name) && g.get("type").and_then(|v| v.as_str()) == Some("Selector") {
            if let Some(gn) = g.get("name").and_then(|v| v.as_str()) {
                if let Err(e) = core_api("PUT", &format!("/proxies/{}", url_encode(gn)), Some(&json!({"name": name}))) {
                    api_errors.push(format!("分组 {} 选择失败：{}", gn, e));
                }
            }
        }
    }
    let grp_name = proxies.values().find(|g| {
        let all: Vec<String> = g.get("all").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect()).unwrap_or_default();
        all.contains(&name) && g.get("name").and_then(|v| v.as_str()).map(|n| sub_names.contains(&n.to_string())).unwrap_or(false)
    }).and_then(|g| g.get("name").and_then(|v| v.as_str()).map(|x| x.to_string()));
    let Some(grp) = grp_name else {
        push_log(shared, "level=error 自动切换失败：在 /proxies 里找不到包含候选节点的订阅分组，未切换也未改写 state");
        return None;
    };
    if let Err(e) = core_api("PUT", "/proxies/PROXY", Some(&json!({"name": grp}))) {
        api_errors.push(format!("PROXY 指向 {} 失败：{}", grp, e));
    }
    if let Err(e) = core_api("PUT", "/proxies/GLOBAL", Some(&json!({"name": "PROXY"}))) {
        api_errors.push(format!("GLOBAL 指向 PROXY 失败：{}", e));
    }
    // 回读确认：PROXY 现在必须指向 grp，且 grp 当前必须是候选节点；不一致不能写 state 假装已切换
    let verified = core_api("GET", "/proxies", None).ok().map(|p| {
        let px = p.get("proxies");
        px.and_then(|x| x.get("PROXY")).and_then(|x| x.get("now")).and_then(|v| v.as_str()) == Some(grp.as_str())
            && px.and_then(|x| x.get(&grp)).and_then(|x| x.get("now")).and_then(|v| v.as_str()) == Some(name.as_str())
    }).unwrap_or(false);
    if !verified || !api_errors.is_empty() {
        let why = if api_errors.is_empty() { "回读确认 PROXY/分组当前节点与目标不一致".to_string() } else { api_errors.join("；") };
        push_log(shared, &format!("level=error 自动切换到 {}（{}）未生效，state 保持原选择：{}", name, grp, why));
        return None;
    }
    // 自动切换必须落盘：只改内核 API 选择，重启后 apply_selection 会把 state 里
    // 旧的死节点又选回去（真机 2026-12-22：11:54 换到硅谷8 查 IP 成功，
    // 11:59 root 常驻重启后选回美国硅谷，之后全 dial 超时）。
    {
        let mut sh = lock_bg(shared);
        if let Some(o) = sh.state.as_object_mut() {
            o.insert("selectedGroup".into(), json!(grp));
            o.insert("selectedNode".into(), json!(name));
            o.insert("selectionSource".into(), json!("auto"));
        }
        persist_after_unlock(shared, sh, "background-or-best-effort state update");
    }
    Some((name, delay))
}
// 节点上游返回 403（如流量用尽/订阅到期）与普通超时区分：继续测速/自动换节点都无意义，而且会把
// 「流量用尽」误报成「找不到候选节点/节点不通」（2026-12-30 真机：Ghelper 300GiB 用尽，全部节点 403）。
fn is_quota_exhausted_line(line: &str) -> bool {
    let l = line.to_lowercase();
    (l.contains("dial proxy") || l.contains("dial global"))
        && (l.contains("err code: 403") || l.contains("流量已用尽") || l.contains("流量用尽")
            || l.contains("订阅已到期") || l.contains("套餐已到期"))
}
fn note_quota_exhausted(shared: &SharedState, line: &str) {
    if !is_quota_exhausted_line(line) { return; }
    let now = now_ms();
    let should_log = {
        let mut st = shared.lock_stats();
        let prev = st.quota_403_at;
        st.quota_403_at = now;
        prev == 0 || now - prev >= 10 * 60 * 1000
    };
    if should_log {
        push_log(shared, "level=warning 节点返回 403：订阅流量可能已用尽或已到期，已暂停自动换节点；请到订阅站查看剩余流量/续费（10 分钟内不重复提示）");
    }
}
fn quota_blocked_recent(shared: &SharedState) -> bool {
    let st = shared.lock_stats();
    if st.quota_exhausted { return true; }
    st.quota_403_at > 0 && now_ms() - st.quota_403_at < 10 * 60 * 1000
}
/// 每次订阅变化（刷新/导入/切换/删除/启动）后，用「当前订阅」的 quotaExhausted/quotaNotice
/// 重新计算全局配额状态。用尽时置位并打一条用户可见提示；充值后刷新订阅变成 false 会自动解除。
fn recompute_quota_state_from_state(shared: &SharedState) {
    let (exhausted, notice) = {
        let sh = lock_bg(shared);
        let cur = sh.state.get("currentSubId").and_then(|v| v.as_str()).unwrap_or("");
        let list = subs(&sh.state);
        let sub = list.iter().find(|s| s.get("id").and_then(|v| v.as_str()) == Some(cur)).or_else(|| list.first());
        let ex = sub.and_then(|s| s.get("quotaExhausted")).and_then(|v| v.as_bool()).unwrap_or(false);
        let notice = sub.and_then(|s| s.get("quotaNotice")).and_then(|v| v.as_str()).unwrap_or("").to_string();
        (ex, notice)
    };
    let should_log = {
        let mut st = shared.lock_stats();
        let was = st.quota_exhausted;
        st.quota_exhausted = exhausted;
        if exhausted { st.quota_403_at = now_ms(); }
        exhausted && !was
    };
    if should_log && !notice.is_empty() {
        push_log(shared, &format!("level=warning {}", notice));
    }
}
fn maybe_switch_on_timeout(shared: &SharedState, line: &str, level: &str) {
    if is_quota_exhausted_line(line) { note_quota_exhausted(shared, line); return; }
    if !["error", "warning"].contains(&level) { return; }
    let lower = line.to_lowercase();
    if !(lower.contains("dial proxy") || lower.contains("dial global")) { return; }
    if !(lower.contains("timeout") || lower.contains("deadline exceeded")) { return; }
    trigger_node_switch(shared);
}
// 真实流量 dial 超时/查 IP 502 时强制换节点（30 秒冷却防抖）。
// 注意 root 内核日志直写 core.log 不过 push_log，靠 polling_loop 尾随文件喂进来；
// 查 IP 失败也直接触发，不等日志。
fn trigger_node_switch(shared: &SharedState) {
    // 上游 403（流量用尽/到期）时测速与换节点都无意义，避免每 30 秒全量测速和误导性「无可用节点」
    if quota_blocked_recent(shared) { return; }
    {
        let mut sh = lock_bg(&shared);
        if sh.stats.node_switching || now_ms() - sh.stats.node_switch_at < 30000 { return; }
        // P1-004：手动选择的节点（订阅分组/香港智能/AI专用/具体节点）不能被自动逻辑覆盖。
        // 只有停在「全球智能」自动池时的 dial 超时才允许自动换节点；手动选择时只写一次限频提示。
        let source = sh.state.get("selectionSource").and_then(|v| v.as_str()).unwrap_or("auto").to_string();
        if source == "manual" {
            sh.stats.node_switch_at = now_ms();
            let label = format!("{} / {}", sh.state.get("selectedGroup").and_then(|v| v.as_str()).unwrap_or("-"),
                sh.state.get("selectedNode").and_then(|v| v.as_str()).unwrap_or("-"));
            drop(sh);
            push_log(shared, &format!("节点 dial 超时：当前是手动选择（{}），按规则不自动切换；请手动测速后换节点", label));
            return;
        }
        sh.stats.node_switching = true; sh.stats.node_switch_at = now_ms();
    }
    let shared2 = shared.clone();
    let shared_err = shared.clone();
    // 守卫 Drop 复位：线程内任何 panic 也会把 node_switching 清掉，
    // 否则标志永久为 true，之后自动切换节点全部被 30 秒冷却判断直接 return
    struct SwitchGuard(SharedState);
    impl Drop for SwitchGuard {
        fn drop(&mut self) {
            lock_bg(&self.0).stats.node_switching = false;
        }
    }
    let spawned = spawn_named("node-auto-switch", move || {
        let _guard = SwitchGuard(shared2.clone());
        let result = (|| -> Option<()> {
            let p = core_api("GET", "/proxies", None).ok()?;
            let mut cur = p.get("proxies")?.get("PROXY")?.get("now")?.as_str()?.to_string();
            let mut in_smart_pool = cur == "全球智能";
            for _ in 0..5 {
                match p.get("proxies")?.get(&cur).and_then(|g| g.get("now")).and_then(|v| v.as_str()) {
                    Some(n) if n != cur => { cur = n.to_string(); if cur == "全球智能" { in_smart_pool = true; } }
                    _ => break,
                }
            }
            // 状态与内核链路可能因外部改动不一致：只要当前真实链路已不在「全球智能」池，就不越权改写
            if !in_smart_pool {
                push_log(&shared2, &format!("节点 dial 超时：当前内核链路（{}）不在「全球智能」自动池，未自动切换", cur));
                return Some(());
            }
            // 真实流量已 dial 超时：不再用测速「还活」否决切换（2026-12-22 实测节点测速 336ms
            // 但真实 dial 全超时、接管后全机没网）。强制换到其它 https 测速活的节点。
            match pick_fastest_alive_excluding(&shared2, &cur) {
                Some((name, delay)) => push_log(&shared2, &format!("节点超时已自动切换到 {}（延迟 {}ms）", name, delay)),
                None => push_log(&shared2, "level=error 节点超时且无可用节点可切换，看日志文件"),
            }
            Some(())
        })();
        let _ = result;
    });
    if let Err(e) = spawned {
        // 线程都没起来：必须立刻复位标志，否则自动切换永久失效
        shared_err.lock_stats().node_switching = false;
        push_log(&shared_err, &format!("level=error 自动切换线程创建失败（本次未切换节点，30 秒后可重试）：{}", e));
    }
}
fn apply_selection(shared: &SharedState) {
    if !core_running(shared) { return; }
    // 2026-12-24 核心修复：mihomo PUT /configs 热重载后 Selector 会回到配置里的第一个成员
    // （旧版没开 profile.store-selected）。TUN 开关/规则改动/订阅刷新每次热重载都把 PROXY 重置成
    // “全球智能”的第一个节点，系统代理仍指向 47617 却走了另一个（可能不通的）节点 → 代理打开没网、
    // 查 IP 与所选节点不一致。所以每次热重载后都必须按 state 重新落选择，并校验成员存在再写。
    if let Err(e) = core_api("PUT", "/proxies/GLOBAL", Some(&json!({"name": "PROXY"}))) {
        push_log(shared, &format!("level=error 恢复节点选择：GLOBAL→PROXY 写入失败（{}）", e));
    }
    let (grp, node) = {
        let sh = lock_bg(&shared);
        let smart = ["全球智能", "香港智能", "AI专用"];
        let sel = sh.state.get("selectedGroup").and_then(|v| v.as_str()).unwrap_or("").to_string();
        let sub_name = current_sub(&sh.state).and_then(|s| s.get("name").and_then(|v| v.as_str()).map(|x| x.to_string()));
        let grp = if smart.contains(&sel.as_str()) || subs(&sh.state).iter().any(|x| x.get("name").and_then(|v| v.as_str()) == Some(sel.as_str())) {
            Some(sel)
        } else { sub_name };
        (grp, sh.state.get("selectedNode").and_then(|v| v.as_str()).unwrap_or("").to_string())
    };
    let proxies = match core_api("GET", "/proxies", None) {
        Ok(p) => p.get("proxies").cloned().unwrap_or(json!({})),
        Err(e) => {
            push_log(shared, &format!("level=error 恢复节点选择：读取 /proxies 失败（{}），本次保持内核默认选择", e));
            return;
        }
    };
    let member = |g: &str, n: &str| -> bool {
        proxies.get(g).and_then(|x| x.get("all")).and_then(|v| v.as_array())
            .map(|a| a.iter().any(|m| m.as_str() == Some(n))).unwrap_or(false)
    };
    if let Some(grp) = grp {
        if proxies.get(&grp).is_some() {
            if let Err(e) = core_api("PUT", "/proxies/PROXY", Some(&json!({"name": grp}))) {
                push_log(shared, &format!("level=error 恢复节点选择：PROXY→{} 写入失败（{}）", grp, e));
                return;
            }
            if !node.is_empty() && member(&grp, &node) {
                let ty = proxies.get(&grp).and_then(|g| g.get("type")).and_then(|v| v.as_str()).unwrap_or("");
                if ty.eq_ignore_ascii_case("Selector") {
                    if let Err(e) = core_api("PUT", &format!("/proxies/{}", url_encode(&grp)), Some(&json!({"name": node}))) {
                        push_log(shared, &format!("level=error 恢复节点选择：分组 {} 切到节点 {} 失败（{}）", grp, node, e));
                    }
                }
            } else if !node.is_empty() {
                push_log(shared, &format!("level=warning 恢复节点选择：分组 {} 里已没有节点 {}（可能订阅已更新），保留分组默认成员", grp, node));
            }
        } else {
            push_log(shared, &format!("level=warning 恢复节点选择：内核里没有分组 {}（订阅可能未加载），本次保持内核默认选择", grp));
        }
    }
}
