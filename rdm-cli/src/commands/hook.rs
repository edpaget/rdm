use anyhow::{Context, Result, bail};

use crate::HookCommand;

/// Runs `rdm hook <command>`. The only subcommand left is `uninstall`,
/// which removes the post-merge/post-commit shims an older rdm release
/// installed.
pub fn run(command: HookCommand) -> Result<()> {
    match command {
        HookCommand::Uninstall => {
            let cwd = std::env::current_dir().context("cannot determine current directory")?;
            let hooks_dir = rdm_git::discover_hooks_dir(&cwd)
                .context("current directory is not inside a git repository")?;

            let mut removed_any = false;
            for name in &["post-merge", "post-commit"] {
                let hook_path = hooks_dir.join(name);
                if !hook_path.exists() {
                    continue;
                }
                let contents = std::fs::read_to_string(&hook_path)
                    .with_context(|| format!("failed to read {name} hook"))?;
                let marker = format!("rdm hook {name}");
                if !contents.contains(&marker) {
                    eprintln!(
                        "{name} hook at {} was not installed by rdm; left untouched",
                        hook_path.display()
                    );
                    continue;
                }
                std::fs::remove_file(&hook_path)
                    .with_context(|| format!("failed to remove {name} hook"))?;
                println!("Removed {name} hook at {}", hook_path.display());
                removed_any = true;
            }
            if !removed_any {
                bail!("no rdm hooks found in {}", hooks_dir.display());
            }
        }
    }
    Ok(())
}
