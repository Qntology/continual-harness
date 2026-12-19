//! POKE-G1 / G5 static hygiene over the bundled overlay assets (assets are embedded at compile time).

pub const DOCK_HTML: &str = include_str!("../assets/dock.html");
pub const DOCK_CSS: &str = include_str!("../assets/dock.css");
pub const DOCK_JS: &str = include_str!("../assets/dock.js");

/// Violations of the zero-CDN / zero-eval / zero-innerHTML / zero-inline-handler rules.
pub fn scan_text(name: &str, text: &str) -> Vec<String> {
    let mut v = vec![];
    let lower = text.to_ascii_lowercase();
    for (pat, why) in [
        ("http://", "external URL"),
        ("https://", "external URL"),
        ("eval(", "eval"),
        ("innerhtml", "innerHTML"),
        ("document.write", "document.write"),
        ("new function", "Function constructor"),
    ] {
        if lower.contains(pat) {
            v.push(format!("{name}: {why} ({pat})"));
        }
    }
    let b = lower.as_bytes();
    for i in 0..b.len().saturating_sub(5) {
        let boundary = matches!(b[i], b' ' | b'\t' | b'\n' | b'"' | b'\'');
        if boundary && b[i + 1] == b'o' && b[i + 2] == b'n' {
            let mut j = i + 3;
            while j < b.len() && b[j].is_ascii_lowercase() {
                j += 1;
            }
            if j > i + 5 && j < b.len() && b[j] == b'=' {
                v.push(format!("{name}: inline handler"));
            }
        }
    }
    v
}

pub fn scan_bundled_assets() -> Vec<String> {
    let mut v = scan_text("dock.html", DOCK_HTML);
    v.extend(scan_text("dock.css", DOCK_CSS));
    v.extend(scan_text("dock.js", DOCK_JS));
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_assets_are_clean() {
        let v = scan_bundled_assets();
        assert!(v.is_empty(), "{v:?}");
    }

    #[test]
    fn scanner_flags_each_rule() {
        let bad = "<a onclick=\"x()\" href=\"https://cdn.example/x.js\"></a><script>eval('1');e.innerHTML='a'</script>";
        assert!(scan_text("t", bad).len() >= 4);
    }

    #[test]
    fn dock_has_two_56px_buttons_and_f12() {
        assert_eq!(DOCK_HTML.matches("class=\"dock-btn\"").count(), 2);
        assert!(DOCK_CSS.contains("min-width: 56px") && DOCK_CSS.contains("min-height: 56px"));
        assert!(DOCK_CSS.contains("rgba(6, 7, 10, 0.78)"));
        assert!(DOCK_JS.contains("F12") && DOCK_JS.contains("350"));
    }
}
