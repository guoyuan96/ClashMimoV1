// ---- 下载流量统计（与 V1 一致）：downloadTotal 差分记账，每小时/每日追加 traffic.log ----
fn local_now() -> chrono::DateTime<chrono::Local> { chrono::Local::now() }
fn date_key(d: &chrono::DateTime<chrono::Local>) -> String { d.format("%Y-%m-%d").to_string() }
fn hour_key(d: &chrono::DateTime<chrono::Local>) -> String { d.format("%Y-%m-%d %H").to_string() }
fn stamp(d: &chrono::DateTime<chrono::Local>) -> String { d.format("%Y-%m-%d %H:%M:%S").to_string() }
fn fmt_bytes(v: f64) -> String {
    let u = ["B", "KB", "MB", "GB", "TB"];
    let (mut i, mut n) = (0usize, v.max(0.0));
    while n >= 1024.0 && i < u.len() - 1 { n /= 1024.0; i += 1; }
    if i == 0 { format!("{} {}", n.round() as u64, u[i]) } else { format!("{:.2} {}", n, u[i]) }
}
fn load_traffic(sh: &mut SharedGuard<'_>) {
    if sh.stats.traffic.is_some() { return; }
    let mut t = std::fs::read_to_string(traffic_stats_file()).ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .filter(|v| v.is_object())
        .unwrap_or_else(|| json!({"startedAt": local_now().to_rfc3339(), "hours":{}, "days":{}, "loggedHours":{}, "summarizedDays":{}, "lastDownTotal":null, "lastSampleAt":null}));
    if let Some(o) = t.as_object_mut() {
        for k in ["hours", "days", "loggedHours", "summarizedDays"] {
            if !o.get(k).map(|v| v.is_object()).unwrap_or(false) { o.insert(k.into(), json!({})); }
        }
        if o.get("startedAt").and_then(|v| v.as_str()).unwrap_or("").is_empty() {
            o.insert("startedAt".into(), json!(local_now().to_rfc3339()));
        }
    }
    sh.stats.traffic = Some(t);
}
fn save_traffic(sh: &mut SharedGuard<'_>, force: bool) {
    if sh.stats.traffic.is_none() || (!sh.stats.traffic_dirty && !force) { return; }
    let _ = std::fs::create_dir_all(data_dir());
    if let Some(t) = &sh.stats.traffic {
        let tmp = traffic_stats_file().with_extension("json.tmp");
        if std::fs::write(&tmp, serde_json::to_string_pretty(t).unwrap_or_default()).is_ok() {
            let _ = std::fs::rename(&tmp, traffic_stats_file());
        }
    }
    sh.stats.traffic_dirty = false;
    sh.stats.traffic_saved_at = now_ms();
}
fn append_traffic_log(line: &str) {
    let f = traffic_log_file();
    if let Some(d) = f.parent() { let _ = std::fs::create_dir_all(d); }
    // P0-007：账本上限 32MB（正常 62 天保留远小于此）；超限只停追加，不截断已有账本
    if std::fs::metadata(&f).map(|m| m.len()).unwrap_or(0) > 32 * 1024 * 1024 { return; }
    if let Ok(mut fh) = std::fs::OpenOptions::new().create(true).append(true).open(&f) {
        let _ = writeln!(fh, "{}", line);
    }
}
fn finalize_traffic(sh: &mut SharedGuard<'_>) {
    load_traffic(sh);
    let now = local_now();
    let cur_hour = hour_key(&now);
    let today = date_key(&now);
    let mut events: Vec<(String, String)> = Vec::new();
    let started_str = sh.stats.traffic.as_ref().and_then(|t| t.get("startedAt")).and_then(|v| v.as_str()).unwrap_or("").to_string();
    let started = chrono::DateTime::parse_from_rfc3339(&started_str).map(|d| d.with_timezone(&chrono::Local)).unwrap_or(now);
    let mut traffic_dirty = false;
    if let Some(t) = sh.stats.traffic.as_mut().and_then(|v| v.as_object_mut()) {
        let hours: Vec<String> = t.get("hours").and_then(|v| v.as_object()).map(|o| o.keys().cloned().collect()).unwrap_or_default();
        let mut sorted = hours; sorted.sort();
        for k in sorted {
            if k >= cur_hour { continue; }
            if t.get("loggedHours").and_then(|v| v.get(&k)).and_then(|v| v.as_bool()) == Some(true) { continue; }
            let bytes = t.get("hours").and_then(|v| v.get(&k)).and_then(|v| v.as_f64()).unwrap_or(0.0).max(0.0);
            let partial = if hour_key(&started) == k && started.format("%M%S").to_string() != "0000" {
                format!("（收集始于 {}，部分时段）", started.format("%H:%M:%S"))
            } else { String::new() };
            events.push((format!("{}:59", k), format!("{} [流量统计] {}:00–{}:59 下载流量 {}（{} B）{}", stamp(&now), k, k, fmt_bytes(bytes), bytes.round() as u64, partial)));
            if let Some(lh) = t.get_mut("loggedHours").and_then(|v| v.as_object_mut()) { lh.insert(k, json!(true)); }
            traffic_dirty = true;
        }
        let days: Vec<String> = t.get("days").and_then(|v| v.as_object()).map(|o| o.keys().cloned().collect()).unwrap_or_default();
        let mut sorted = days; sorted.sort();
        for d in sorted {
            if d >= today { continue; }
            if t.get("summarizedDays").and_then(|v| v.get(&d)).and_then(|v| v.as_bool()) == Some(true) { continue; }
            let bytes = t.get("days").and_then(|v| v.get(&d)).and_then(|v| v.as_f64()).unwrap_or(0.0).max(0.0);
            let partial = if date_key(&started) == d && started.format("%H%M%S").to_string() != "000000" {
                format!("（收集始于 {}，非全天）", stamp(&started))
            } else { String::new() };
            events.push((format!("{} 23:59:59", d), format!("{} [流量统计] {} 全天下载流量 {}（{} B，00:00–23:59）{}", stamp(&now), d, fmt_bytes(bytes), bytes.round() as u64, partial)));
            if let Some(sd) = t.get_mut("summarizedDays").and_then(|v| v.as_object_mut()) { sd.insert(d, json!(true)); }
            traffic_dirty = true;
        }
    }
    if traffic_dirty { sh.stats.traffic_dirty = true; }
    events.sort();
    for (_, line) in &events { append_traffic_log(line); }
    if !events.is_empty() {
        // 账本封顶：小时 62 天、每日 400 天
        let hour_cut = hour_key(&(now - chrono::Duration::days(62)));
        let day_cut = date_key(&(now - chrono::Duration::days(400)));
        if let Some(t) = sh.stats.traffic.as_mut().and_then(|v| v.as_object_mut()) {
            for (map, cut) in [("hours", &hour_cut), ("loggedHours", &hour_cut), ("days", &day_cut), ("summarizedDays", &day_cut)] {
                if let Some(o) = t.get_mut(map).and_then(|v| v.as_object_mut()) {
                    o.retain(|k, _| k >= cut);
                }
            }
        }
        save_traffic(sh, true);
    }
}
fn record_traffic_sample(sh: &mut SharedGuard<'_>, down_total: u64) {
    load_traffic(sh);
    let now = local_now();
    let (prev_total, prev_at) = match sh.stats.traffic.as_ref() {
        Some(t) => (t.get("lastDownTotal").and_then(|v| v.as_u64()),
            t.get("lastSampleAt").and_then(|v| v.as_str()).and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok()).map(|d| d.with_timezone(&chrono::Local))),
        None => return,
    };
    let delta = match prev_total {
        Some(p) if down_total >= p => down_total - p,
        Some(_) => down_total, // 内核重启累计归零
        None => 0,
    };
    let mut at = prev_at.filter(|p| *p <= now).unwrap_or(now);
    {
        let Some(t) = sh.stats.traffic.as_ref() else { return; };
        let logged = t.get("loggedHours").and_then(|v| v.get(hour_key(&at))).and_then(|v| v.as_bool()) == Some(true)
            || t.get("summarizedDays").and_then(|v| v.get(date_key(&at))).and_then(|v| v.as_bool()) == Some(true);
        if logged { at = now; }
    }
    let (hk, dk) = (hour_key(&at), date_key(&at));
    if let Some(t) = sh.stats.traffic.as_mut().and_then(|v| v.as_object_mut()) {
        for (map, key) in [("hours", &hk), ("days", &dk)] {
            if let Some(o) = t.get_mut(map).and_then(|v| v.as_object_mut()) {
                let cur = o.get(key).and_then(|v| v.as_u64()).unwrap_or(0);
                o.insert(key.clone(), json!(cur + delta));
            }
        }
        t.insert("lastDownTotal".into(), json!(down_total));
        t.insert("lastSampleAt".into(), json!(now.to_rfc3339()));
    }
    sh.stats.traffic_dirty = true;
    finalize_traffic(sh);
    if now_ms() - sh.stats.traffic_saved_at > 60000 { save_traffic(sh, false); }
}
fn traffic_snapshot(sh: &mut SharedGuard<'_>) -> Value {
    load_traffic(sh);
    let now = local_now();
    let today = date_key(&now);
    let yesterday = date_key(&(now - chrono::Duration::days(1)));
    let log_size = std::fs::metadata(traffic_log_file()).map(|m| m.len()).unwrap_or(0);
    let Some(t) = sh.stats.traffic.as_ref() else {
        return json!({"today": today, "todayDown": 0, "yesterday": yesterday, "yesterdayDown": 0, "hourDown": 0,
            "startedAt": Value::Null, "logFile": traffic_log_file().to_string_lossy(), "logSize": log_size});
    };
    let get = |map: &str, key: &str| t.get(map).and_then(|v| v.get(key)).and_then(|v| v.as_u64()).unwrap_or(0);
    json!({"today": today, "todayDown": get("days", &today), "yesterday": yesterday,
      "yesterdayDown": get("days", &yesterday), "hourDown": get("hours", &hour_key(&now)),
      "startedAt": t.get("startedAt").cloned().unwrap_or(Value::Null),
      "logFile": traffic_log_file().to_string_lossy(),
      "logSize": log_size})
}

