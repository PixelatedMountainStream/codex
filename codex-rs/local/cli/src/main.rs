//! `codex-local`: seeds an isolated home and delegates to upstream's CLI (hook H1).
//!
//! Upstream `codex-rs/cli/src/main.rs` is included as this crate's root so its private
//! `dispatch_cli(argv, ..)` is callable with codex-local's own argv; `build.rs` sets
//! `cfg(codex_local)`, which disables upstream's stock `fn main`.

include!("../../../cli/src/main.rs");

/// codex-local registers its resume/model hooks in-process, so the TUI must run
/// in-process too; upstream's app-server daemon would drop them and needs a package
/// codex-local does not ship. Insert `--no-daemon` for plain TUI, `resume` and `fork`
/// unless the user chose `--remote` or already passed the flag. Anything that does
/// not parse (help, errors) is passed through unchanged.
fn inject_no_daemon(argv: Vec<std::ffi::OsString>) -> Vec<std::ffi::OsString> {
    let Ok(cli) = MultitoolCli::try_parse_from(argv.clone()) else {
        return argv;
    };
    let (eligible, remote, sub_no_daemon) = match &cli.subcommand {
        None => (true, false, false),
        Some(Subcommand::Resume(c)) => (
            true,
            c.remote.remote.is_some(),
            c.config_overrides.0.no_daemon,
        ),
        Some(Subcommand::Fork(c)) => (
            true,
            c.remote.remote.is_some(),
            c.config_overrides.0.no_daemon,
        ),
        Some(_) => (false, false, false),
    };
    if !eligible
        || remote
        || cli.remote.remote.is_some()
        || cli.interactive.no_daemon
        || sub_no_daemon
        || argv.is_empty()
    {
        return argv;
    }
    let mut out = argv;
    out.insert(1, "--no-daemon".into());
    out
}

fn main() -> anyhow::Result<()> {
    codex_build_info::initialize!();
    let args: Vec<std::ffi::OsString> = std::env::args_os().collect();
    // Mirror upstream main(): the sandbox-launcher re-exec bypasses Clap, and must run before
    // codex-local config seeding and model preflight.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    if args.get(1).map(std::ffi::OsString::as_os_str)
        == Some(std::ffi::OsStr::new("--codex-run-as-sandbox-launcher"))
    {
        return arg0_dispatch_or_else(move |arg0_paths: Arg0DispatchPaths| async move {
            anyhow::ensure!(
                std::env::args_os().len() == 2,
                "--codex-run-as-sandbox-launcher does not accept additional arguments"
            );
            codex_cli::shared_sandbox_launcher::run(arg0_paths.codex_linux_sandbox_exe).await
        });
    }
    let action = codex_local_cli::prepare(
        args,
        &codex_local_cli::process_env,
        codex_local_cli::user_home_dir(),
    )?;
    let (engine, argv, codex_home, preflight_root, probe_model) = match action {
        codex_local_cli::Action::Version(v) => {
            println!("{v}");
            return Ok(());
        }
        codex_local_cli::Action::SyncConfig => return Ok(()),
        codex_local_cli::Action::Run {
            engine,
            argv,
            codex_home,
            preflight_root,
            probe_model,
        } => (engine, argv, codex_home, preflight_root, probe_model),
    };
    if let Some(root) = &preflight_root {
        let down = codex_local_cli::preflight_check(root);
        // Probe the other engines' ports even when the default is unreachable.
        if let Some(model) = &probe_model
            && let Some(hint) = codex_local_cli::engine_hint(root, model)
        {
            eprintln!("{hint}");
        }
        if let Err(e) = down {
            eprintln!("{}", codex_local_cli::preflight_failure_message(root, &e));
            std::process::exit(1);
        }
    }
    // SAFETY: still single-threaded; no runtime or worker threads exist yet.
    unsafe { std::env::set_var("CODEX_HOME", &codex_home) };
    codex_local_models::register();
    codex_local_models::codec::register(codex_local_cli::codec_mode(engine));
    codex_local_resume::register();
    // Mirror upstream main(): arg0_dispatch strips the credential before helpers start.
    let resume_token = std::env::var(codex_arg0::TERMINAL_RESUME_TOKEN_ENV).ok();
    let remote_control_disabled = codex_app_server::take_remote_control_disabled_env();
    arg0_dispatch_or_else(move |arg0_paths: Arg0DispatchPaths| async move {
        let dispatch = dispatch_cli(
            inject_no_daemon(argv),
            arg0_paths,
            remote_control_disabled,
            resume_token,
        );
        if let Some(tui) = Box::pin(dispatch).await? {
            tui.await?;
        }
        Ok(())
    })
}

#[cfg(test)]
mod no_daemon_tests {
    use super::inject_no_daemon;

    #[test]
    fn injection_decision_table() {
        let cases: &[(&[&str], bool)] = &[
            (&["x"], true),
            (&["x", "fix the bug"], true),
            (&["x", "resume", "0192-abc"], true),
            (&["x", "resume", "--last"], true),
            (&["x", "fork", "--last"], true),
            (&["x", "--no-daemon"], false),
            (&["x", "resume", "--last", "--no-daemon"], false),
            (&["x", "--remote", "ws://h:1"], false),
            (&["x", "resume", "--last", "--remote", "ws://h:1"], false),
            (&["x", "exec", "hi"], false),
            (&["x", "app-server"], false),
            (&["x", "app-server", "daemon", "start"], false),
            (&["x", "--help"], false),
            (&["x", "--bogus"], false),
            (&["x", "--", "exec"], true),
        ];
        for (args, injected) in cases {
            let argv: Vec<std::ffi::OsString> = args.iter().map(Into::into).collect();
            let out = inject_no_daemon(argv.clone());
            if *injected {
                let mut want = argv;
                want.insert(1, "--no-daemon".into());
                assert_eq!(out, want, "{args:?}");
            } else {
                assert_eq!(out, argv, "{args:?}");
            }
        }
    }
}
