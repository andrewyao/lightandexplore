/// Counts one `name` event for this app with a best-effort beacon to `/api/e`.
pub fn track(name: &'static str) {
    let body = format!(r#"{{"app":"explore","name":"{name}"}}"#);
    if let Some(w) = web_sys::window() {
        let _ = w.navigator().send_beacon_with_opt_str("/api/e", Some(&body));
    }
}
