//! The output of the worktrees extension's commands in the shared
//! rendering vocabulary: `rdm review source` ([`review_source`]) and the
//! local operations' `rdm worktree …` and `rdm verify run` ([`view`]).

/// `rdm review source`: the source identity a review of an item binds — its
/// item, repository, checkout, branch, base and head, a head that moved
/// from the expected one, why the base fell back, and a declared no-code
/// review — then its changed files and its diff, in the shared rendering
/// vocabulary.
///
/// # Errors
///
/// The decode error, when `output` is not a source identity.
pub fn review_source(output: &serde_json::Value) -> Result<rdm_host::View, serde_json::Error> {
    let identity: crate::source::ReviewSource = serde_json::from_value(output.clone())?;
    let mut fields = vec![
        ("Item", identity.item),
        ("Repository", identity.repository),
        ("Path", identity.path),
        ("Branch", identity.branch),
        ("Base", identity.base),
        ("Head", identity.head),
    ];
    if let Some(moved) = identity.head_moved_from {
        fields.push(("Head moved from", moved));
    }
    if let Some(note) = identity.base_note {
        fields.push(("Base note", note));
    }
    if identity.no_code {
        fields.push(("No code", "declared".to_string()));
    }
    let mut view = rdm_host::View::new().fields(fields);
    if !identity.changed_files.is_empty() {
        view = view.list(identity.changed_files);
    }
    if !identity.diff_text.is_empty() {
        view = view.body(identity.diff_text);
    }
    Ok(view)
}

/// The worktree and `verify.run` operations' outputs in the shared
/// rendering vocabulary: each builder reads what its operation returned.
pub mod view {
    use rdm_host::View;
    use serde::Deserialize;
    use serde_json::Value;

    use crate::landing::{Decision, Range, Report};

    /// The fields of one worktree the views print.
    #[derive(Deserialize)]
    struct Worktree {
        item: String,
        branch: String,
        path: String,
        #[serde(default)]
        dirty: bool,
        #[serde(default = "managed")]
        rdm_managed: bool,
    }

    fn managed() -> bool {
        true
    }

    /// `worktree.add`: the worktree's path alone, so `path=$(rdm worktree
    /// add …)` captures it.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a worktree.
    pub fn add(output: &Value) -> Result<View, serde_json::Error> {
        let worktree: Worktree = serde_json::from_value(output.clone())?;
        Ok(View::new().paragraph(worktree.path))
    }

    /// `worktree.list`: a table of the worktrees, each path last so no
    /// column is padded to its length, or that there are none.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a list of worktrees.
    pub fn list(output: &Value) -> Result<View, serde_json::Error> {
        let worktrees: Vec<Worktree> = serde_json::from_value(output.clone())?;
        let rows = worktrees
            .into_iter()
            .map(|w| {
                let dirty = if w.dirty { "yes" } else { "no" };
                vec![w.item, w.branch, dirty.to_string(), w.path]
            })
            .collect();
        Ok(View::new().table(
            ["Item", "Branch", "Dirty", "Path"]
                .map(String::from)
                .to_vec(),
            rows,
            Some("No rdm worktrees.".to_string()),
        ))
    }

    /// `worktree.current`: the checkout's item, branch and path — noting an
    /// item inferred from the branch name — or that it is in none.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is neither a worktree nor `null`.
    pub fn current(output: &Value) -> Result<View, serde_json::Error> {
        let current: Option<Worktree> = serde_json::from_value(output.clone())?;
        Ok(View::new().paragraph(match current {
            Some(c) => {
                let inferred = if c.rdm_managed {
                    ""
                } else {
                    "  (inferred from branch)"
                };
                format!("{}  {}  {}{inferred}", c.item, c.branch, c.path)
            }
            None => "Not in an rdm worktree.".to_string(),
        }))
    }

    /// `worktree.land-check`: how far the branch can land, or what is in the
    /// way, a line for each commit, with the commands that lead out.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a landing check's.
    pub fn land_check(output: &Value) -> Result<View, serde_json::Error> {
        let report: Report = serde_json::from_value(output.clone())?;
        let Report {
            branch,
            default_branch,
            decision,
            review,
        } = &report;
        let mut view = View::new();
        if decision.blocked {
            view = blocked(view, branch, decision, review.as_ref());
        } else {
            view = view.paragraph(match &decision.commit {
                Some(commit) => format!("{branch} can land on {default_branch} up to {commit}."),
                None => format!("{branch} has nothing to land on {default_branch}."),
            });
            view = view.paragraph(format!("Done with it: {}", decision.phases.join(", ")));
            if !decision.tip {
                view = view.paragraph(match decision.remaining {
                    1 => format!("1 commit stays on {branch}."),
                    n => format!("{n} commits stay on {branch}."),
                });
            }
        }
        for note in &decision.notes {
            view = view.paragraph(format!("Note: {note}"));
        }
        Ok(view)
    }

    /// Each kind of thing in the way of [`land_check`], and its way out.
    // docs/specs/review/land-check.md#the-ways-out
    fn blocked(view: View, branch: &str, decision: &Decision, review: Option<&Range>) -> View {
        let mut view = view.paragraph(format!("{branch} cannot land."));
        if !decision.unapproved.is_empty() {
            view = view.paragraph("Phases that may not land:").list(
                decision
                    .unapproved
                    .iter()
                    .map(|u| format!("{}: {}", u.phase, u.reason))
                    .collect(),
            );
            if decision.unapproved.iter().any(|u| u.status == "reviewed") {
                view = view
                    .paragraph("If somebody did review the commits of such a phase, record it:")
                    .body(
                        "rdm plan create <plan> --implements phase/<roadmap>/<phase> --title \
                         \"…\" --body \"…\" --no-edit   # only if it has none\n\
                         rdm review start --on change/<head> --base <base> --implements \
                         plan/<plan> --no-edit\n\
                         rdm review submit <review> --verdict approve --no-edit\n",
                    );
            }
        }
        if !decision.unreviewed.is_empty() {
            view = view
                .paragraph(
                    "Commits in the way that no approving review of a `reviewed` or `done` phase \
                     covers:",
                )
                .list(
                    decision
                        .unreviewed
                        .iter()
                        .map(|c| format!("{} {}", c.sha, c.subject))
                        .collect(),
                )
                .paragraph("Finish the review of the phase that each belongs to, and land again.");
        }
        if !decision.missing.is_empty() {
            view = view
                .paragraph(format!(
                    "Approved commits that are not on {branch} any more, under any id:"
                ))
                .list(
                    decision
                        .missing
                        .iter()
                        .map(|m| {
                            format!("{} {} ({}, review {})", m.sha, m.subject, m.phase, m.review)
                        })
                        .collect(),
                )
                .paragraph(
                    "Review the phase again as it is now, with a new change review of its plan.",
                );
        }
        if let (false, Some(Range { base, head })) = (decision.changed.is_empty(), review) {
            view = view
                .paragraph("Approved commits whose content changed since:")
                .list(
                    decision
                        .changed
                        .iter()
                        .map(|c| format!("{} {} ({})", c.new, c.subject, c.phase))
                        .collect(),
                )
                .paragraph("What changed in each:")
                .body(
                    decision
                        .changed
                        .iter()
                        .map(|c| {
                            format!(
                                "git range-diff --creation-factor=999 {}^! {}^!\n",
                                c.old, c.new
                            )
                        })
                        .collect::<String>(),
                )
                .paragraph("One approving review of the roadmap over this range vouches for them:")
                .body(format!(
                    "rdm review start --on change/{head} --base {base} --implements {branch} \
                     --no-edit\n"
                ));
        }
        view
    }

    /// `worktree.remove`: what was removed, as the caller named it, and its
    /// branch, which for a phase is that of its roadmap.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` names no target or branch.
    pub fn remove(output: &Value) -> Result<View, serde_json::Error> {
        #[derive(Deserialize)]
        struct Removed {
            target: String,
            branch: String,
        }
        let Removed { target, branch } = serde_json::from_value(output.clone())?;
        Ok(View::new().paragraph(format!("Removed worktree for {target} (branch {branch})")))
    }

    /// `worktree.prune`: a table of what each worktree came to, each path
    /// last, and the counts, or that there was nothing to prune.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a prune report.
    pub fn prune(output: &Value) -> Result<View, serde_json::Error> {
        #[derive(Deserialize)]
        struct Pruned {
            item: String,
            path: String,
            action: String,
            reason: Option<String>,
            error: Option<String>,
        }
        #[derive(Deserialize)]
        struct Report {
            results: Vec<Pruned>,
            dry_run: bool,
            removed: usize,
            would_remove: usize,
            skipped_dirty: usize,
            branch_kept: usize,
            failed: usize,
        }
        let report: Report = serde_json::from_value(output.clone())?;
        if report.results.is_empty() {
            return Ok(View::new().paragraph("No done worktrees to prune."));
        }
        let rows = report
            .results
            .into_iter()
            .map(|r| {
                let outcome = match r.action.as_str() {
                    "removed" => "removed".to_string(),
                    "would-remove" => "would remove".to_string(),
                    "skipped-dirty" => "skipped (dirty — pass --force)".to_string(),
                    "removed-branch-kept" => {
                        format!("removed, branch kept ({})", r.reason.unwrap_or_default())
                    }
                    "failed" => format!("failed: {}", r.error.unwrap_or_default()),
                    other => other.to_string(),
                };
                vec![r.item, outcome, r.path]
            })
            .collect();
        let counts = if report.dry_run {
            format!(
                "{} would be removed, {} skipped (dirty).",
                report.would_remove, report.skipped_dirty
            )
        } else {
            format!(
                "{} removed, {} branch kept, {} skipped (dirty), {} failed.",
                report.removed, report.branch_kept, report.skipped_dirty, report.failed
            )
        };
        Ok(View::new()
            .table(
                ["Item", "Outcome", "Path"].map(String::from).to_vec(),
                rows,
                None,
            )
            .paragraph(counts))
    }

    /// `worktree.throwaway`: the worktree's path alone, so `path=$(rdm
    /// worktree throwaway …)` captures it.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a throwaway worktree.
    pub fn throwaway(output: &Value) -> Result<View, serde_json::Error> {
        let made: crate::json::ThrowawayJson = serde_json::from_value(output.clone())?;
        Ok(View::new().paragraph(made.path))
    }

    /// `worktree.throwaway-remove`: whether there was one to remove.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a removal's.
    pub fn throwaway_remove(output: &Value) -> Result<View, serde_json::Error> {
        #[derive(Deserialize)]
        struct Removal {
            id: String,
            removed: bool,
        }
        let Removal { id, removed } = serde_json::from_value(output.clone())?;
        Ok(View::new().paragraph(if removed {
            format!("Removed throwaway worktree {id}")
        } else {
            format!("No throwaway worktree {id}.")
        }))
    }

    /// `verify.run`: the command's output tail, then whether it passed —
    /// or that no command is configured.
    ///
    /// # Errors
    ///
    /// The decode error, when `output` is not a verification report.
    pub fn verify_run(output: &Value) -> Result<View, serde_json::Error> {
        #[derive(Deserialize)]
        struct Report {
            resolved: bool,
            command: Option<String>,
            exit: Option<i32>,
            tail: Option<String>,
        }
        let report: Report = serde_json::from_value(output.clone())?;
        if !report.resolved {
            return Ok(View::new().paragraph("unresolved"));
        }
        let mut view = View::new();
        if let Some(tail) = report.tail.filter(|tail| !tail.is_empty()) {
            view = view.body(tail);
        }
        let command = report.command.unwrap_or_default();
        Ok(view.paragraph(match report.exit {
            Some(0) => format!("verify: passed ({command})"),
            Some(code) => format!("verify: FAILED with exit {code} ({command})"),
            // A signal-killed command, or an item that names no worktree:
            // the exit status tells them apart, so the text claims neither.
            None => format!("verify: FAILED — the command was not run to completion ({command})"),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rdm_host::view::NoSpell;
    use serde_json::json;

    fn identity(extra: serde_json::Value) -> serde_json::Value {
        let mut identity = json!({
            "item": "rdm:task/fix",
            "repository": "/src/.git",
            "path": "/src",
            "branch": "task/fix",
            "base": "b".repeat(40),
            "head": "a".repeat(40),
            "changedFiles": ["src/lib.rs"],
            "diffText": "diff --git a/src/lib.rs b/src/lib.rs\n",
            "noCode": false
        });
        identity
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        identity
    }

    #[test]
    fn review_source_lists_the_identity_its_files_and_its_diff() {
        assert_eq!(
            review_source(&identity(json!({}))).unwrap().text(&NoSpell),
            format!(
                "Item: rdm:task/fix\nRepository: /src/.git\nPath: /src\nBranch: task/fix\n\
                 Base: {}\nHead: {}\n\nsrc/lib.rs\n\n\
                 diff --git a/src/lib.rs b/src/lib.rs\n",
                "b".repeat(40),
                "a".repeat(40)
            )
        );
    }

    #[test]
    fn review_source_names_a_moved_head_a_base_note_and_no_code() {
        let text = review_source(&identity(json!({
            "changedFiles": [],
            "diffText": "",
            "noCode": true,
            "headMovedFrom": "c".repeat(40),
            "baseNote": "merge-base with main"
        })))
        .unwrap()
        .text(&NoSpell);
        assert!(
            text.ends_with(&format!(
                "Head moved from: {}\nBase note: merge-base with main\nNo code: declared\n",
                "c".repeat(40)
            )),
            "{text}"
        );
        assert!(review_source(&json!({})).is_err());
    }
}
