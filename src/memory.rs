//! lull://memory: private memory per WebView2 process (PLAN.md's RAM
//! strategy, point 7), so each milestone can be measured the same way.

use crate::engine::{ProcessReport, private_bytes};

/// Counts of the tabs, for the summary line.
pub struct TabCounts {
    pub total: usize,
    pub awake: usize,
    pub asleep: usize,
    pub unloaded: usize,
}

fn mb(bytes: u64) -> String {
    format!("{:.1}", bytes as f64 / (1024.0 * 1024.0))
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub fn page(mut procs: Vec<ProcessReport>, tabs: TabCounts) -> String {
    let own = private_bytes(std::process::id());
    let order = |k: &str| ["Browser", "Graphics", "Pages", "Utility"].iter().position(|x| *x == k).unwrap_or(9);
    procs.sort_by(|a, b| order(a.kind).cmp(&order(b.kind)).then(b.private.cmp(&a.private)));
    let total = own + procs.iter().map(|p| p.private).sum::<u64>();

    let mut rows = format!("<tr><td>Lull</td><td>{}</td><td class=n>{}</td></tr>", std::process::id(), mb(own));
    for p in &procs {
        rows += &format!("<tr><td>{}</td><td>{}</td><td class=n>{}</td></tr>", p.kind, p.pid, mb(p.private));
    }
    format!(
        r#"<!DOCTYPE html><html><head><meta charset=utf-8><meta http-equiv=refresh content=3>
<title>Memory: {} MB</title><meta name=color-scheme content="light dark"><style>
body{{font:14px "Segoe UI Variable Text","Segoe UI",sans-serif;margin:32px;max-width:900px}}
h1{{font-size:22px;font-weight:600;margin:0 0 4px}} p{{opacity:.7;margin:0 0 20px}}
table{{border-collapse:collapse;width:100%}} td,th{{text-align:left;padding:6px 10px;border-bottom:1px solid #8883}}
th{{font-weight:600;opacity:.7}} .n{{text-align:right;font-variant-numeric:tabular-nums}}
tfoot td{{font-weight:600;border:0}}
</style></head><body>
<h1>{} MB</h1>
<p>Private memory across {} processes. {} tabs: {} awake, {} asleep, {} not loaded. Updates every 3 seconds.</p>
<table><thead><tr><th>Process</th><th>ID</th><th class=n>MB</th></tr></thead>
<tbody>{rows}</tbody><tfoot><tr><td>Total</td><td></td><td class=n>{}</td></tr></tfoot></table>
</body></html>"#,
        mb(total),
        mb(total),
        procs.len() + 1,
        tabs.total,
        tabs.awake,
        tabs.asleep,
        tabs.unloaded,
        mb(total)
    )
}

pub fn not_found(uri: &str) -> String {
    format!(
        r#"<!DOCTYPE html><html><head><meta charset=utf-8><title>Not found</title><meta name=color-scheme content="light dark"></head>
<body style="font:14px 'Segoe UI',sans-serif;margin:32px"><p>Lull has no page at {}.</p></body></html>"#,
        esc(uri)
    )
}
