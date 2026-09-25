// ABOUTME: Renders a merge plan as the human-readable summary shown before applying.
// ABOUTME: One summary line, then one line per updated, missing, or conflicting entry.

use crate::import::merge::Plan;
use crate::model::Host;

pub fn render(plan: &Plan, hosts: &[Host], strip_domains: &[String]) -> String {
    let display = |id: &str| {
        hosts
            .iter()
            .find(|h| h.id == id)
            .map_or_else(|| id.to_string(), |h| h.display_name(strip_domains))
    };

    let mut lines = vec![format!(
        "+{} new  ~{} updated  {} missing  {} conflict{}",
        plan.new.len(),
        plan.updated.len(),
        plan.missing.len(),
        plan.conflicts.len(),
        if plan.conflicts.len() == 1 { "" } else { "s" },
    )];
    for (id, record) in &plan.updated {
        lines.push(format!("  ~ {} ({})", display(id), record.key));
    }
    for id in &plan.missing {
        lines.push(format!("  - {} (missing)", display(id)));
    }
    for conflict in &plan.conflicts {
        lines.push(format!("  ! {}: {}", conflict.record.key, conflict.reason));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::import::merge::Conflict;
    use crate::model::SourceData;

    #[test]
    fn renders_summary_and_details() {
        let hosts = vec![
            Host {
                id: "A".into(),
                name: Some("runner".into()),
                ..Host::default()
            },
            Host {
                id: "B".into(),
                name: Some("old-db".into()),
                ..Host::default()
            },
        ];
        let rec = |key: &str| SourceData {
            key: key.into(),
            ..SourceData::default()
        };
        let plan = Plan {
            new: vec![rec("vm-3"), rec("vm-4")],
            updated: vec![("A".into(), rec("vm-1"))],
            unchanged: vec![],
            missing: vec!["B".into()],
            conflicts: vec![Conflict {
                record: rec("vm-5"),
                reason: "ip matches 2 hosts".into(),
            }],
        };
        assert_eq!(
            render(&plan, &hosts, &[]),
            "+2 new  ~1 updated  1 missing  1 conflict\n\
             \x20 ~ runner (vm-1)\n\
             \x20 - old-db (missing)\n\
             \x20 ! vm-5: ip matches 2 hosts"
        );
    }

    #[test]
    fn empty_plan_pluralizes_conflicts() {
        assert_eq!(
            render(&Plan::default(), &[], &[]),
            "+0 new  ~0 updated  0 missing  0 conflicts"
        );
    }
}
