use std::process;

use anyhow::Result;
use clap::{CommandFactory, FromArgMatches};
#[cfg(not(feature = "git"))]
use rdm_store_fs::FsStore;

mod cli;
#[cfg(feature = "ext-agent-config")]
mod command_reference;
mod commands;
mod extensions;
mod generated;
mod paths;
// `commands::review` and `commands::op` read the source repo, through
// `git`-gated code: without the feature there is no repository to discover.
#[cfg(feature = "git")]
mod source_repo;
mod table;
mod workspace;

pub(crate) use cli::*;

#[cfg(feature = "git")]
pub(crate) type AppStore = rdm_store_git::GitStore;
#[cfg(not(feature = "git"))]
pub(crate) type AppStore = FsStore;

fn main() {
    if let Err(err) = run() {
        eprintln!("error: {err:#}");
        process::exit(1);
    }
}

/// What the command line asked for.
enum Parsed {
    /// A derived command: its matches against `Cli`.
    Derived(clap::ArgMatches),
    /// A generated command: an operation of a trusted executable extension.
    Generated(Box<generated::Invoked>),
}

/// Parses the command line against the derived CLI with the first-party
/// commands in place ([`generated::first_party`]: built from the built-in
/// host alone, which starts nothing). Only when the line may name a
/// generated command ([`generated::wants_generated`]) and the global config
/// trusts an executable extension is the full extension host built first,
/// its generated commands added beside the others; otherwise — every
/// derived and first-party command, its help and its errors — no global
/// config is read and no executable extension is involved.
fn parse() -> Parsed {
    let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    let (builtin, first_party) = generated::first_party();
    let derived = first_party.augment(Cli::command());
    if generated::wants_generated(args.get(1..).unwrap_or_default(), &derived) {
        // Quietly: a malformed global config is warned about once, by the
        // command that runs, not at parse time.
        let global = rdm_core::root::read_global_config().or_default();
        if global.trusted_extensions().next().is_some() {
            return generated::parse(&args, global);
        }
    }
    if !first_party.has_first_party() {
        return Parsed::Derived(derived.get_matches_from(args));
    }
    generated::first_party_parsed(builtin, first_party, derived.get_matches_from(args))
}

fn run() -> Result<()> {
    // Two-step parse (instead of `Cli::parse()`) so `matches.value_source("root")`
    // is available: clap merges the `--root` flag and `RDM_ROOT` env var into a
    // single `cli.root` value, so the two are otherwise indistinguishable once
    // parsed — `info` needs to know which one actually supplied the value.
    let matches = match parse() {
        Parsed::Derived(matches) => matches,
        Parsed::Generated(invoked) => return invoked.run(),
    };
    let root_source = matches.value_source("root");
    let cli = Cli::from_arg_matches(&matches).unwrap_or_else(|e| e.exit());

    paths::warn_no_index(cli.no_index);

    let global_config = paths::load_global_config();

    // Bare `cost` reads Claude Code transcripts, not the plan repo: it needs
    // no root, no `rdm.toml` and no project, so no check below refuses it.
    // `cost report` reads run records, so it opens the plan repo like any
    // other command.
    #[cfg(feature = "ext-runs")]
    if let Command::Cost {
        command: None,
        session,
        workflow_run,
    } = cli.command
    {
        return commands::cost::run(
            session,
            workflow_run,
            cli.format.unwrap_or(OutputFormat::Human),
        );
    }

    // `rdm ext` manages what a plan repo's required extensions are checked
    // against, so it is refused only for a repo requiring a newer rdm, not
    // for an unmet requirement: it is how one is met.
    if let Command::Ext { command } = cli.command {
        paths::ensure_supported(cli.root.clone(), &global_config)?;
        return commands::ext::run(command, cli.root, &global_config, cli.format);
    }

    // Handle config commands early — some don't need a repo.
    if let Command::Config { command } = cli.command {
        paths::ensure_openable(cli.root.clone(), &global_config, None)?;
        return commands::config::run(command, &cli.root, &global_config);
    }

    let repo = paths::open_repo(cli.root, cli.format, &global_config, None)?;
    // `show --numbered` prints only the numbered body; an explicit request
    // for a structured format alongside it is a contradiction, not a
    // preference to silently ignore.
    if let Some(explicit @ (OutputFormat::Json | OutputFormat::Table)) = cli.format
        && cli.command.is_numbered_show()
    {
        anyhow::bail!(
            "--numbered prints the plain numbered body and cannot be combined with --format {explicit}; drop --format (or use --format human/markdown)"
        );
    }

    // Guard: non-init commands require rdm.toml to exist at the resolved root.
    // Exempt commands (Init, Bootstrap, Describe, AgentConfig, Hook, Model,
    // Info) are allowed to proceed without rdm.toml.
    let exempt = match &cli.command {
        // Info is diagnostic, like Describe/Model — it must work pre-`rdm
        // init` so a plugin resolving its environment can detect "no plan
        // repo here" rather than being blocked by this guard first.
        Command::Init { .. } | Command::Describe { .. } | Command::Info { .. } => true,
        #[cfg(feature = "ext-models")]
        Command::Model { .. } => true,
        #[cfg(feature = "ext-agent-config")]
        Command::AgentConfig { .. } => true,
        #[cfg(feature = "git")]
        Command::Bootstrap { .. } | Command::Hook { .. } => true,
        // All other commands require rdm.toml.
        _ => false,
    };
    if !exempt {
        repo.require_plan_repo()?;
    }
    let paths::OpenRepo {
        root,
        raw_config: raw_repo_config,
        config: repo_config,
        format,
    } = repo;

    match cli.command {
        Command::Config { .. } | Command::Ext { .. } => {
            unreachable!("handled above")
        }
        #[cfg(feature = "ext-runs")]
        Command::Cost { command: None, .. } => unreachable!("handled above"),
        #[cfg(feature = "ext-runs")]
        Command::Cost {
            command: Some(CostCommand::Report { roadmap, project }),
            ..
        } => {
            let store = commands::make_store(&root)?;
            commands::cost_report::run(&store, &repo_config, &roadmap, project, format)?;
        }
        Command::Init {
            default_project,
            default_format,
            #[cfg(feature = "git")]
            remote,
        } => commands::init::run(
            &root,
            &global_config,
            default_project,
            default_format,
            #[cfg(feature = "git")]
            remote,
        )?,

        #[cfg(feature = "git")]
        Command::Bootstrap {
            plan_repo,
            path,
            branch,
            init,
            token,
            print_root,
            command,
        } => commands::bootstrap::run_command(
            plan_repo, path, branch, init, token, command, print_root, cli.format,
        )?,

        Command::Project { command } => {
            let mut store = commands::make_store(&root)?;
            commands::project::run(command, &mut store, format)?;
        }

        #[cfg(feature = "ext-roadmaps")]
        Command::Roadmap { command } => {
            let mut store = commands::make_store(&root)?;
            commands::roadmap::run(command, &mut store, &repo_config, format)?;
        }

        #[cfg(feature = "ext-roadmaps")]
        Command::Phase { command } => {
            let mut store = commands::make_store(&root)?;
            commands::phase::run(
                command,
                &mut store,
                &root,
                &repo_config,
                &raw_repo_config,
                &global_config,
                format,
            )?;
        }

        #[cfg(feature = "ext-tasks")]
        Command::Task { command } => {
            let mut store = commands::make_store(&root)?;
            commands::task::run(
                command,
                &mut store,
                &root,
                &repo_config,
                &raw_repo_config,
                &global_config,
                format,
            )?;
        }

        Command::Op { command } => commands::op::run(command, &root, &global_config, format)?,

        #[cfg(feature = "ext-plans")]
        Command::Plan { command } => {
            let mut store = commands::make_store(&root)?;
            commands::plan::run(command, &mut store, &repo_config, &global_config, format)?;
        }

        #[cfg(feature = "ext-runs")]
        Command::Run { command } => {
            let mut store = commands::make_store(&root)?;
            commands::run::run(command, &mut store, &repo_config, &global_config, format)?;
        }

        #[cfg(feature = "ext-roadmaps")]
        Command::Promote {
            task_slug,
            roadmap_slug,
            into,
            body,
            no_edit,
            project,
        } => commands::promote::run(
            &root,
            &repo_config,
            &global_config,
            task_slug,
            roadmap_slug,
            into,
            body,
            no_edit,
            project,
        )?,

        #[cfg(feature = "ext-roadmaps")]
        Command::Tree { project, active } => {
            commands::tree::run(&root, &repo_config, &global_config, format, project, active)?
        }

        Command::Describe { entity } => commands::describe::run(format, entity)?,

        #[cfg(feature = "ext-agent-config")]
        Command::AgentConfig {
            platform,
            project,
            out,
            principles_file,
            skills,
            user,
            plugin,
            agents,
        } => commands::agent_config::run(
            platform,
            project,
            out,
            principles_file,
            skills,
            user,
            plugin,
            agents,
            &root,
            &global_config,
        )?,

        #[cfg(feature = "ext-search")]
        Command::Search {
            query,
            kinds,
            status,
            project,
            tags,
            limit,
            min_score_ratio,
        } => commands::search::run(
            &root,
            &global_config,
            format,
            query,
            kinds,
            status,
            project,
            tags,
            limit,
            min_score_ratio,
        )?,

        #[cfg(feature = "server")]
        Command::Serve {
            port,
            bind,
            quick_filter,
        } => commands::serve::run(root, &repo_config, port, bind, quick_filter)?,

        #[cfg(feature = "git")]
        Command::Status { fetch, all } => {
            // Read off the repo's own rdm.toml only: a global `remote.default`
            // must not change what `rdm status` reports.
            let remote = raw_repo_config
                .remote
                .as_ref()
                .and_then(|r| r.default.as_deref());
            commands::status::run(&root, format, remote, fetch, all)?
        }

        #[cfg(feature = "git")]
        Command::Commit {
            message,
            all,
            changeset,
        } => commands::commit::run(&root, &global_config, format, message, all, changeset)?,

        #[cfg(feature = "git")]
        Command::Discard { force, all } => commands::discard::run(&root, format, force, all)?,

        #[cfg(feature = "git")]
        Command::Conflicts => commands::conflicts::run(&root)?,

        #[cfg(feature = "git")]
        Command::Resolve { file } => commands::resolve::run(&root, file)?,

        #[cfg(feature = "git")]
        Command::Remote { command } => {
            let mut store = commands::make_store(&root)?;
            commands::remote::run(command, &mut store, &repo_config)?;
        }

        #[cfg(feature = "git")]
        Command::Hook { command } => {
            commands::hook::run(command)?;
        }

        #[cfg(feature = "ext-worktrees")]
        Command::Worktree { command } => {
            commands::worktree::run(command, &root, &repo_config, &global_config, format)?;
        }

        #[cfg(feature = "git")]
        Command::Verify { command } => {
            commands::verify::run(
                command,
                &root,
                &repo_config,
                &raw_repo_config,
                &global_config,
                format,
            )?;
        }

        Command::Session { command } => {
            commands::session::run(&root, format, command)?;
        }

        #[cfg(all(feature = "git", feature = "ext-reviews"))]
        Command::Review { command } => {
            let mut store = commands::make_store(&root)?;
            commands::review::run(
                command,
                &mut store,
                &root,
                &repo_config,
                &raw_repo_config,
                &global_config,
                format,
            )?;
        }

        #[cfg(feature = "ext-roadmaps")]
        Command::List { project, all, tags } => {
            commands::list::run(&root, &repo_config, format, project, all, &tags)?
        }

        #[cfg(feature = "ext-roadmaps")]
        Command::Next { roadmap, project } => {
            let mut store = commands::make_store(&root)?;
            commands::next::run(&mut store, &repo_config, format, roadmap, project)?;
        }

        Command::Info { project } => commands::info::run(
            &root,
            root_source,
            &global_config,
            &raw_repo_config,
            format,
            cli.format,
            project,
        )?,

        #[cfg(feature = "ext-models")]
        Command::Model { command } => {
            // Strict: a rejected `[models]` table — in the repo `rdm.toml` or
            // the global config — must fail loudly here, not resolve built-in
            // defaults behind a warning.
            let model_config = paths::load_model_config_strict(&root)?;
            commands::model::run(command, &model_config, format)?;
        }

        #[cfg(feature = "ext-search")]
        Command::Backlog { command } => {
            let mut store = commands::make_store(&root)?;
            commands::backlog::run(command, &mut store, &repo_config, &global_config, format)?;
        }
        Command::Tag { command } => {
            let mut store = commands::make_store(&root)?;
            commands::tag::run(command, &mut store, &repo_config, format)?;
        }
        Command::Migrate { command } => {
            let mut store = commands::make_store(&root)?;
            commands::migrate::run(command, &mut store, format)?;
        }
        Command::Link { command } => {
            let mut store = commands::make_store(&root)?;
            commands::link::run(command, &mut store, &repo_config, format)?;
        }
        Command::Backlinks { reference, project } => {
            let mut store = commands::make_store(&root)?;
            commands::backlinks::run(&mut store, &repo_config, format, reference, project)?;
        }
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::path::PathBuf;

    #[test]
    fn expand_root_tilde_expands_to_home() {
        let home = env::var("HOME").unwrap();
        let result = paths::expand_root(PathBuf::from("~")).unwrap();
        assert_eq!(result, PathBuf::from(&home));
    }

    #[test]
    fn expand_root_tilde_slash_expands_to_home_subpath() {
        let home = env::var("HOME").unwrap();
        let result = paths::expand_root(PathBuf::from("~/foo/bar")).unwrap();
        assert_eq!(result, PathBuf::from(format!("{home}/foo/bar")));
    }

    #[test]
    fn expand_root_dot_resolves_to_cwd() {
        let cwd = env::current_dir().unwrap();
        let result = paths::expand_root(PathBuf::from(".")).unwrap();
        assert_eq!(result, cwd);
    }

    #[test]
    fn expand_root_dotdot_resolves_relative_to_cwd() {
        let cwd = env::current_dir().unwrap();
        let result = paths::expand_root(PathBuf::from("../foo")).unwrap();
        let expected = cwd.parent().unwrap().join("foo");
        assert_eq!(result, expected);
    }

    #[test]
    fn expand_root_absolute_path_unchanged() {
        let result = paths::expand_root(PathBuf::from("/tmp/plans")).unwrap();
        assert_eq!(result, PathBuf::from("/tmp/plans"));
    }
}
