use assert_cmd::Command;
use predicates::prelude::*;
use tempfile::TempDir;

#[path = "common/sandbox.rs"]
mod sandbox;
#[cfg(feature = "git")]
use sandbox::git_test_support::git_command;

/// `rdm` with `xdg_dir` as its config dir.
///
/// `xdg_dir` must be a writable temp directory since `rdm init`
/// creates the global config file when there is none.
fn rdm(xdg_dir: &TempDir) -> Command {
    let mut cmd = sandbox::rdm();
    cmd.env("XDG_CONFIG_HOME", xdg_dir.path());
    cmd
}

#[test]
fn init_creates_plan_repo() {
    let dir = TempDir::new().unwrap();
    let xdg = TempDir::new().unwrap();
    rdm(&xdg)
        .arg("--root")
        .arg(dir.path())
        .arg("init")
        .assert()
        .success()
        .stdout(predicate::str::contains("Initialized plan repo"));

    assert!(dir.path().join("rdm.toml").exists());
    assert!(
        !dir.path().join("INDEX.md").exists(),
        "init must not seed an INDEX.md — nothing in rdm generates one any more"
    );
}

#[test]
fn init_twice_fails() {
    let dir = TempDir::new().unwrap();
    let xdg = TempDir::new().unwrap();
    rdm(&xdg)
        .arg("--root")
        .arg(dir.path())
        .arg("init")
        .assert()
        .success();

    rdm(&xdg)
        .arg("--root")
        .arg(dir.path())
        .arg("init")
        .assert()
        .failure()
        .stderr(predicate::str::contains("already initialized"));
}

#[test]
fn init_via_rdm_root_env_var() {
    let dir = TempDir::new().unwrap();
    let xdg = TempDir::new().unwrap();
    rdm(&xdg)
        .env("RDM_ROOT", dir.path())
        .arg("init")
        .assert()
        .success()
        .stdout(predicate::str::contains("Initialized plan repo"));

    assert!(dir.path().join("rdm.toml").exists());
}

#[test]
fn root_flag_overrides_rdm_root_env() {
    let env_dir = TempDir::new().unwrap();
    let flag_dir = TempDir::new().unwrap();
    let xdg = TempDir::new().unwrap();

    rdm(&xdg)
        .env("RDM_ROOT", env_dir.path())
        .arg("--root")
        .arg(flag_dir.path())
        .arg("init")
        .assert()
        .success();

    // Flag dir should have the repo, env dir should not
    assert!(flag_dir.path().join("rdm.toml").exists());
    assert!(!env_dir.path().join("rdm.toml").exists());
}

#[test]
fn init_with_default_project() {
    let dir = TempDir::new().unwrap();
    let xdg = TempDir::new().unwrap();
    rdm(&xdg)
        .arg("--root")
        .arg(dir.path())
        .arg("init")
        .arg("--default-project")
        .arg("myproj")
        .assert()
        .success()
        .stdout(predicate::str::contains("default project: myproj"));

    // rdm.toml should contain default_project
    let toml_str = std::fs::read_to_string(dir.path().join("rdm.toml")).unwrap();
    assert!(toml_str.contains("default_project"));
    assert!(toml_str.contains("myproj"));

    // Project directory should exist
    assert!(dir.path().join("projects/myproj").exists());
}

#[test]
fn init_with_default_format() {
    let dir = TempDir::new().unwrap();
    let xdg = TempDir::new().unwrap();
    rdm(&xdg)
        .arg("--root")
        .arg(dir.path())
        .arg("init")
        .arg("--default-format")
        .arg("json")
        .assert()
        .success()
        .stdout(predicate::str::contains("default format: json"));

    // Global config should contain default_format
    let global_path = xdg.path().join("rdm/config.toml");
    let global_str = std::fs::read_to_string(global_path).unwrap();
    assert!(global_str.contains("default_format"));
    assert!(global_str.contains("json"));
}

#[test]
fn init_with_invalid_format_fails() {
    let dir = TempDir::new().unwrap();
    let xdg = TempDir::new().unwrap();
    rdm(&xdg)
        .arg("--root")
        .arg(dir.path())
        .arg("init")
        .arg("--default-format")
        .arg("xml")
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid default_format"));

    // No files should be created
    assert!(!dir.path().join("rdm.toml").exists());
}

#[test]
fn init_creates_parent_dirs() {
    let dir = TempDir::new().unwrap();
    let xdg = TempDir::new().unwrap();
    let nested = dir.path().join("a/b/c");
    rdm(&xdg)
        .arg("--root")
        .arg(&nested)
        .arg("init")
        .assert()
        .success();

    assert!(nested.join("rdm.toml").exists());
    assert!(!nested.join("INDEX.md").exists());
}

#[test]
fn init_creates_global_config() {
    let dir = TempDir::new().unwrap();
    let xdg = TempDir::new().unwrap();
    rdm(&xdg)
        .arg("--root")
        .arg(dir.path())
        .arg("init")
        .assert()
        .success();

    // Global config should exist even without --default-format
    let global_path = xdg.path().join("rdm/config.toml");
    assert!(global_path.exists());
}

/// [`sandbox::rdm`] has its config dir below `/dev/null`, where not even root
/// can create one: there is no user configuration, and none can be written.
#[test]
fn init_does_not_name_a_global_config_it_could_not_create() {
    let dir = TempDir::new().unwrap();
    sandbox::rdm()
        .arg("--root")
        .arg(dir.path())
        .arg("init")
        .assert()
        .success()
        .stdout(predicate::str::contains("repo config:"))
        .stdout(predicate::str::contains("global config:").not());
}

/// The format was asked for, so losing it is not a success.
#[test]
fn init_with_default_format_fails_when_it_cannot_be_saved() {
    let dir = TempDir::new().unwrap();
    sandbox::rdm()
        .arg("--root")
        .arg(dir.path())
        .args(["init", "--default-format", "json"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("failed to save global config"));
}

#[test]
fn init_prints_summary() {
    let dir = TempDir::new().unwrap();
    let xdg = TempDir::new().unwrap();
    rdm(&xdg)
        .arg("--root")
        .arg(dir.path())
        .arg("init")
        .assert()
        .success()
        .stdout(predicate::str::contains("repo config:"))
        .stdout(predicate::str::contains("global config:"))
        .stdout(predicate::str::contains("Next steps:"))
        .stdout(predicate::str::contains("rdm project create"));
}

#[test]
fn init_with_all_flags() {
    let dir = TempDir::new().unwrap();
    let xdg = TempDir::new().unwrap();
    rdm(&xdg)
        .arg("--root")
        .arg(dir.path())
        .arg("init")
        .arg("--default-project")
        .arg("myproj")
        .arg("--default-format")
        .arg("table")
        .assert()
        .success()
        .stdout(predicate::str::contains("default project: myproj"))
        .stdout(predicate::str::contains("default format: table"));

    // Verify repo config
    let toml_str = std::fs::read_to_string(dir.path().join("rdm.toml")).unwrap();
    assert!(toml_str.contains("myproj"));

    // Verify global config
    let global_path = xdg.path().join("rdm/config.toml");
    let global_str = std::fs::read_to_string(global_path).unwrap();
    assert!(global_str.contains("table"));

    // Verify project directory exists
    assert!(dir.path().join("projects/myproj").exists());
}

#[test]
fn no_subcommand_shows_usage() {
    let xdg = TempDir::new().unwrap();
    rdm(&xdg)
        .assert()
        .failure()
        .stderr(predicate::str::contains("Usage"));
}

// -- init --remote tests --

/// Creates a valid rdm plan repo with a project, then bare-clones it.
/// Returns (source_dir, bare_dir).
#[cfg(feature = "git")]
fn setup_remote_source(xdg: &TempDir) -> (TempDir, TempDir) {
    let source = TempDir::new().unwrap();
    rdm(xdg)
        .arg("--root")
        .arg(source.path())
        .arg("init")
        .arg("--default-project")
        .arg("demo")
        .assert()
        .success();
    rdm(xdg)
        .arg("--root")
        .arg(source.path())
        .args(["commit", "-m", "seed: init plan repo"])
        .assert()
        .success();

    let bare = TempDir::new().unwrap();
    // bare clone deletes the dir and recreates it, so use a subpath
    let bare_path = bare.path().join("repo.git");
    git_command()
        .args(["clone", "--bare"])
        .arg(source.path())
        .arg(&bare_path)
        .output()
        .unwrap();

    // Return the bare dir (we use bare_path inside)
    (source, bare)
}

#[test]
#[cfg(feature = "git")]
fn init_remote_clones_repo() {
    let xdg = TempDir::new().unwrap();
    let (_source, bare) = setup_remote_source(&xdg);
    let bare_path = bare.path().join("repo.git");
    let target = TempDir::new().unwrap();
    let target_path = target.path().join("cloned");

    rdm(&xdg)
        .arg("--root")
        .arg(&target_path)
        .arg("init")
        .arg("--remote")
        .arg(bare_path.to_str().unwrap())
        .assert()
        .success()
        .stdout(predicate::str::contains("Cloned plan repo from"));

    assert!(target_path.join("rdm.toml").exists());
    assert!(!target_path.join("INDEX.md").exists());
}

#[test]
#[cfg(feature = "git")]
fn init_remote_with_default_format() {
    let xdg = TempDir::new().unwrap();
    let (_source, bare) = setup_remote_source(&xdg);
    let bare_path = bare.path().join("repo.git");
    let target = TempDir::new().unwrap();
    let target_path = target.path().join("cloned");

    rdm(&xdg)
        .arg("--root")
        .arg(&target_path)
        .arg("init")
        .arg("--remote")
        .arg(bare_path.to_str().unwrap())
        .arg("--default-format")
        .arg("json")
        .assert()
        .success()
        .stdout(predicate::str::contains("default format: json"));

    let global_path = xdg.path().join("rdm/config.toml");
    let global_str = std::fs::read_to_string(global_path).unwrap();
    assert!(global_str.contains("json"));
}

#[test]
#[cfg(feature = "git")]
fn init_remote_rejects_default_project() {
    let xdg = TempDir::new().unwrap();

    rdm(&xdg)
        .arg("--root")
        .arg("/tmp/does-not-matter")
        .arg("init")
        .arg("--remote")
        .arg("https://example.com/repo.git")
        .arg("--default-project")
        .arg("myproj")
        .assert()
        .failure()
        .stderr(predicate::str::contains("cannot be used with"));
}

#[test]
#[cfg(feature = "git")]
fn init_remote_nonempty_target_fails() {
    let xdg = TempDir::new().unwrap();
    let (_source, bare) = setup_remote_source(&xdg);
    let bare_path = bare.path().join("repo.git");
    let target = TempDir::new().unwrap();
    std::fs::write(target.path().join("blocker.txt"), "hi").unwrap();

    rdm(&xdg)
        .arg("--root")
        .arg(target.path())
        .arg("init")
        .arg("--remote")
        .arg(bare_path.to_str().unwrap())
        .assert()
        .failure()
        .stderr(predicate::str::contains("not empty"));
}

#[test]
#[cfg(feature = "git")]
fn init_remote_invalid_rdm_repo() {
    let xdg = TempDir::new().unwrap();
    // Create a plain git repo (no rdm.toml)
    let source = TempDir::new().unwrap();
    git_command()
        .args(["init"])
        .arg(source.path())
        .output()
        .unwrap();
    std::fs::write(source.path().join("README.md"), "# Hello").unwrap();
    git_command()
        .args(["add", "."])
        .current_dir(source.path())
        .output()
        .unwrap();
    git_command()
        .args(["commit", "-m", "init"])
        .current_dir(source.path())
        .output()
        .unwrap();

    let bare = TempDir::new().unwrap();
    let bare_path = bare.path().join("repo.git");
    git_command()
        .args(["clone", "--bare"])
        .arg(source.path())
        .arg(&bare_path)
        .output()
        .unwrap();

    let target = TempDir::new().unwrap();
    let target_path = target.path().join("cloned");

    rdm(&xdg)
        .arg("--root")
        .arg(&target_path)
        .arg("init")
        .arg("--remote")
        .arg(bare_path.to_str().unwrap())
        .assert()
        .failure()
        .stderr(predicate::str::contains("not a valid rdm plan repo"));
}

#[test]
#[cfg(feature = "git")]
fn init_remote_sets_default_remote() {
    let xdg = TempDir::new().unwrap();
    let (_source, bare) = setup_remote_source(&xdg);
    let bare_path = bare.path().join("repo.git");
    let target = TempDir::new().unwrap();
    let target_path = target.path().join("cloned");

    rdm(&xdg)
        .arg("--root")
        .arg(&target_path)
        .arg("init")
        .arg("--remote")
        .arg(bare_path.to_str().unwrap())
        .assert()
        .success()
        .stdout(predicate::str::contains("default remote: origin"));

    let toml_str = std::fs::read_to_string(target_path.join("rdm.toml")).unwrap();
    assert!(toml_str.contains("[remote]"));
    assert!(toml_str.contains("origin"));
}

#[test]
#[cfg(all(feature = "git", feature = "ext-roadmaps"))]
fn init_remote_repo_is_usable() {
    let xdg = TempDir::new().unwrap();
    let (_source, bare) = setup_remote_source(&xdg);
    let bare_path = bare.path().join("repo.git");
    let target = TempDir::new().unwrap();
    let target_path = target.path().join("cloned");

    rdm(&xdg)
        .arg("--root")
        .arg(&target_path)
        .arg("init")
        .arg("--remote")
        .arg(bare_path.to_str().unwrap())
        .assert()
        .success();

    // Should be able to list roadmaps in the cloned repo
    rdm(&xdg)
        .arg("--root")
        .arg(&target_path)
        .arg("roadmap")
        .arg("list")
        .arg("--project")
        .arg("demo")
        .assert()
        .success();
}

/// Rewriting a configuration rdm could not read would drop what it holds:
/// access settings that restrict `rdm serve`, say.
#[test]
fn init_leaves_a_global_config_it_cannot_read() {
    for broken in [
        &b"[server.access]\nuser_heade = \"X-User\"\nlevel = \"read\"\n"[..],
        b"[server.access\n",
        b"\xff",
    ] {
        let dir = TempDir::new().unwrap();
        let xdg = TempDir::new().unwrap();
        let global = xdg.path().join("rdm/config.toml");
        std::fs::create_dir_all(global.parent().unwrap()).unwrap();
        std::fs::write(&global, broken).unwrap();
        let init = |args: &[&str]| {
            let mut cmd = rdm(&xdg);
            cmd.arg("--root").arg(dir.path().join("repo")).arg("init");
            cmd.args(args).assert()
        };
        // A format it could not save stops it before it makes anything.
        init(&["--default-format", "json"])
            .failure()
            .stderr(predicate::str::contains("config.toml"));
        assert!(!dir.path().join("repo").exists());
        assert_eq!(std::fs::read(&global).unwrap(), broken);
        // Without one it has nothing to save there.
        init(&[])
            .success()
            .stdout(predicate::str::contains("global config:").not());
        assert!(dir.path().join("repo/rdm.toml").exists());
        assert_eq!(std::fs::read(&global).unwrap(), broken);
    }
}

/// So does the init that clones a plan repo.
#[cfg(feature = "git")]
#[test]
fn init_remote_leaves_a_global_config_it_cannot_read() {
    let (_source, bare) = setup_remote_source(&TempDir::new().unwrap());
    let (dir, xdg) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let global = xdg.path().join("rdm/config.toml");
    let broken = "[server.access]\nuser_heade = \"X-User\"\nlevel = \"read\"\n";
    std::fs::create_dir_all(global.parent().unwrap()).unwrap();
    std::fs::write(&global, broken).unwrap();
    rdm(&xdg)
        .arg("--root")
        .arg(dir.path().join("repo"))
        .args(["init", "--remote"])
        .arg(bare.path().join("repo.git"))
        .assert()
        .success();
    assert_eq!(std::fs::read_to_string(&global).unwrap(), broken);
}

/// Writes a user configuration into `xdg` that rdm would not write back as it
/// is, last modified on a date long past, and returns its path.
fn write_own_global_config(xdg: &TempDir) -> std::path::PathBuf {
    let global = xdg.path().join("rdm/config.toml");
    std::fs::create_dir_all(global.parent().unwrap()).unwrap();
    std::fs::write(&global, OWN_GLOBAL_CONFIG).unwrap();
    std::fs::File::options()
        .write(true)
        .open(&global)
        .unwrap()
        .set_modified(long_ago())
        .unwrap();
    global
}

const OWN_GLOBAL_CONFIG: &str = "# mine\ndefault_format = \"json\"\nfuture_key = 1\n";

fn long_ago() -> std::time::SystemTime {
    std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000)
}

fn assert_own_global_config_untouched(global: &std::path::Path) {
    assert_eq!(std::fs::read_to_string(global).unwrap(), OWN_GLOBAL_CONFIG);
    assert_eq!(
        std::fs::metadata(global).unwrap().modified().unwrap(),
        long_ago()
    );
}

#[test]
fn init_leaves_an_existing_global_config_as_it_is() {
    let (dir, xdg) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let global = write_own_global_config(&xdg);
    rdm(&xdg)
        .arg("--root")
        .arg(dir.path())
        .arg("init")
        .assert()
        .success()
        .stdout(predicate::str::contains("global config:"));
    assert_own_global_config_untouched(&global);
}

#[cfg(feature = "git")]
#[test]
fn init_remote_leaves_an_existing_global_config_as_it_is() {
    let (_source, bare) = setup_remote_source(&TempDir::new().unwrap());
    let (dir, xdg) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let global = write_own_global_config(&xdg);
    rdm(&xdg)
        .arg("--root")
        .arg(dir.path().join("repo"))
        .args(["init", "--remote"])
        .arg(bare.path().join("repo.git"))
        .assert()
        .success()
        .stdout(predicate::str::contains("global config:"));
    assert_own_global_config_untouched(&global);
}

#[test]
fn init_with_default_format_keeps_other_settings() {
    let (dir, xdg) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let global = xdg.path().join("rdm/config.toml");
    std::fs::create_dir_all(global.parent().unwrap()).unwrap();
    std::fs::write(&global, "default_project = \"demo\"\n").unwrap();
    rdm(&xdg)
        .arg("--root")
        .arg(dir.path())
        .args(["init", "--default-format", "json"])
        .assert()
        .success();
    let written = std::fs::read_to_string(&global).unwrap();
    assert!(written.contains("default_project = \"demo\""), "{written}");
    assert!(written.contains("default_format = \"json\""), "{written}");
}
