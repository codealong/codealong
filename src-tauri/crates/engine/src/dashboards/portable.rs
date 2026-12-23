//! A dashboard as another computer may have it, to read and no more: what it shows, without what
//! runs (a custom section's page), what only means something here (its keeper, links to sessions and
//! todos, live boards) or who wrote it and what it said before. Your own computers' copies
//! (peers/dashboards.rs) and teammates' (sharing/network/dashboards.rs) are both this, made by who
//! sends one and again by who takes it, so a computer that sends more than this gives nothing more.

use anyhow::Result;

use super::{check, Content, Dashboard, Writer};

fn share_link(link: &str) -> bool {
    (link.starts_with("https://") || link.starts_with("http://") || link.starts_with("pr:")) && check::link(link).is_ok()
}

/// The user opts into sharing visible data. Keep previous versions, executable HTML,
/// local board selectors, keeper settings, links to local objects and extra fields here.
pub(crate) fn portable(mut d: Dashboard) -> Result<Dashboard> {
    check::id(&d.id)?;
    check::name(&d.name)?;
    anyhow::ensure!(d.sections.len() <= check::MOST_SECTIONS, "Too many dashboard sections.");
    d.keeper = None;
    d.pinned = false;
    d.extra.clear();
    for s in &mut d.sections {
        check::section_id(&s.id)?;
        s.history.clear();
        s.trends.clear();
        s.body.source = None;
        s.written.by = Writer::You;
        match &mut s.body.content {
            Content::Live { .. } | Content::Custom { .. } => {
                s.body.content = Content::Note { text: "Open this section on its original computer.".into() };
            }
            Content::Stats { stats } => for stat in stats {
                stat.by = None;
                if stat.link.as_deref().is_some_and(|l| !share_link(l)) { stat.link = None; }
            },
            Content::Items { items, .. } => for item in items { item.links.retain(|l| share_link(l)); },
            Content::Feed { entries } => for entry in entries {
                entry.by = None;
                entry.links.retain(|l| share_link(l));
            },
            Content::Note { .. } => {}
        }
        check::body(&mut s.body, &s.id, s.written.at)?;
    }
    Ok(d)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dashboards::Version;

    #[test]
    fn a_portable_page_cannot_run_a_keeper_leak_history_or_load_html() {
        let mut page: Dashboard = serde_json::from_value(serde_json::json!({
            "id":"d-1", "name":"Status", "project":"Example", "keeper":{"kind":"bot","id":"private"}, "pinned":true,
            "private":"unknown", "sections":[{
                "id":"part", "title":"Section", "source":"private",
                "content":{"kind":"custom", "html":"private", "data":"private"},
                "written":{"by":{"kind":"session","title":"private","key":"private"}, "at":2, "rev":2}
            }]
        })).unwrap();
        let s = &mut page.sections[0];
        s.history.push(Version { body: s.body.clone(), written: s.written.clone() });
        let out = portable(page).unwrap();
        assert!(matches!(out.sections[0].body.content, Content::Note{ .. }));
        assert!(!serde_json::to_string(&out).unwrap().contains("private"));
        // Where its maker lists it is theirs: another computer lists its copy as it likes.
        assert!(!out.pinned);
    }
}
