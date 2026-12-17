use anyhow::{Context, Result};
use rdm_core::json::MigrateLinksJson;
use rdm_core::ops::migrate::{self, LinkMigration, SkipReason};

use crate::commands;
use crate::{AppStore, MigrateCommand, OutputFormat};

/// Runs a `rdm migrate` subcommand.
///
/// `rdm migrate links` stages every respelled document, and the raised
/// `rdm.toml`, as one changeset; `--dry-run` works out the same change and
/// stages nothing. Both report the bare references left as written. `--format json` prints one [`MigrateLinksJson`] document;
/// every other format prints the human report.
///
/// # Errors
///
/// Returns an error if a document does not parse, `rdm.toml` cannot be
/// raised, staging fails, or the report cannot be serialized.
pub fn run(command: MigrateCommand, store: &mut AppStore, format: OutputFormat) -> Result<()> {
    match command {
        MigrateCommand::Links { dry_run } => {
            let migration = if dry_run {
                migrate::plan_link_migration(crate::extensions::kinds(), store)
                    .context("failed to plan the link migration")?
            } else {
                let planned = migrate::plan_link_migration(crate::extensions::kinds(), store)
                    .context("failed to migrate links")?;
                if planned.is_empty() {
                    planned
                } else {
                    commands::commit_mutation(store, "failed to migrate links", |store| {
                        migrate::migrate_links(crate::extensions::kinds(), store)
                    })?
                }
            };
            match format {
                OutputFormat::Json => println!(
                    "{}",
                    serde_json::to_string_pretty(&MigrateLinksJson::new(&migration, dry_run))
                        .context("failed to serialize the link migration")?
                ),
                _ => print!("{}", render_human(&migration, dry_run)),
            }
        }
    }
    Ok(())
}

/// The human report of `migration`: each document respelled with its
/// fields, the `min_rdm_version` raise, and each bare reference left as
/// written for a hand edit.
fn render_human(migration: &LinkMigration, dry_run: bool) -> String {
    let (rewrite, raise, leave) = if dry_run {
        ("Would rewrite", "Would raise", "Would leave")
    } else {
        ("Rewrote", "Raised", "Left")
    };
    let mut out = if migration.is_empty() {
        if migration.skipped.is_empty() {
            return "No bare references to migrate.\n".to_string();
        }
        format!(
            "No bare references to migrate; {} left as written:\n",
            migration.skipped.len()
        )
    } else {
        let mut out = format!("{rewrite} {} document(s):\n", migration.documents.len());
        for doc in &migration.documents {
            out.push_str(&format!("  {} ({})\n", doc.path, doc.fields.join(", ")));
        }
        if let Some(version) = &migration.min_rdm_version {
            out.push_str(&format!(
                "{raise} min_rdm_version in rdm.toml to {version}\n"
            ));
        }
        if !migration.skipped.is_empty() {
            out.push_str(&format!(
                "{leave} {} bare reference(s) as written:\n",
                migration.skipped.len()
            ));
        }
        out
    };
    for skip in &migration.skipped {
        let why = match skip.reason {
            SkipReason::Anchored => "anchored",
            SkipReason::Alias => "aliased",
            SkipReason::MultiLineBlock => "multi-line block scalar",
        };
        out.push_str(&format!(
            "  {} {}: {:?} ({why} — edit by hand)\n",
            skip.path, skip.field, skip.value
        ));
    }
    out
}
