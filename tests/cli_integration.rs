use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tempfile::TempDir;

fn kith_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_kith"))
}

fn run_kith(home: &Path, args: &[&str]) -> Output {
    Command::new(kith_bin())
        .arg("--home")
        .arg(home)
        .args(args)
        .output()
        .expect("failed to execute kith binary")
}

fn stdout_str(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr_str(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn init_install_preserves_existing_user_content_and_uninstall_restores_exact_file() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();

    // Seed pre-existing hand-written Claude & Codex instructions.
    let claude_path = home.join(".claude").join("CLAUDE.md");
    fs::create_dir_all(claude_path.parent().unwrap()).unwrap();
    let original_claude = "# Existing personal Claude rules\n\nKeep commits small.\n";
    fs::write(&claude_path, original_claude).unwrap();

    // 1. Init discovers existing files without modifying them.
    let init_out = run_kith(home, &["init", "--preset", "t3-standard"]);
    assert!(
        init_out.status.success(),
        "stderr: {}",
        stderr_str(&init_out)
    );
    assert!(stdout_str(&init_out).contains("Existing runtime instruction files discovered"));
    assert_eq!(fs::read_to_string(&claude_path).unwrap(), original_claude);

    // 2. Preview install makes zero writes and reports preserved user lines.
    let preview = run_kith(home, &["install"]);
    assert!(preview.status.success(), "stderr: {}", stderr_str(&preview));
    let preview_txt = stdout_str(&preview);
    assert!(preview_txt.contains("preview — pass --apply to write"));
    assert!(preview_txt.contains("preserved 3 existing user lines (0 modified/deleted)"));
    assert_eq!(fs::read_to_string(&claude_path).unwrap(), original_claude);

    // 3. Apply install writes blocks, preserves user text, creates first-touch backup.
    let applied = run_kith(home, &["install", "--apply"]);
    assert!(applied.status.success(), "stderr: {}", stderr_str(&applied));
    let updated_claude = fs::read_to_string(&claude_path).unwrap();
    assert!(updated_claude.starts_with(original_claude.trim_end()));
    assert!(updated_claude.contains("<!-- kith:begin -->"));
    assert!(updated_claude.contains("<!-- kith:end -->"));
    assert!(home.join(".local/share/kith/profiles/coder.md").is_file());
    assert!(home.join(".local/share/kith/backups").is_dir());

    // 4. Doctor passes cleanly.
    let doc = run_kith(home, &["doctor"]);
    assert!(
        doc.status.success(),
        "stdout: {}\nstderr: {}",
        stdout_str(&doc),
        stderr_str(&doc)
    );
    assert!(stdout_str(&doc).contains("kith doctor: OK"));

    // 5. Uninstall strips only kith blocks and leaves pre-existing Claude file byte-identical.
    let un = run_kith(home, &["uninstall", "--apply"]);
    assert!(un.status.success(), "stderr: {}", stderr_str(&un));
    assert_eq!(fs::read_to_string(&claude_path).unwrap(), original_claude);
    assert!(!home.join(".local/share/kith/profiles/coder.md").exists());
}

#[test]
fn init_import_copies_existing_runtime_rules_into_agreements() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();

    let codex_path = home.join(".codex").join("AGENTS.md");
    fs::create_dir_all(codex_path.parent().unwrap()).unwrap();
    let custom_rules = "# My custom Codex rules\n\n- Always benchmark before optimizing.\n";
    fs::write(&codex_path, custom_rules).unwrap();

    let out = run_kith(home, &["init", "--import", "codex"]);
    assert!(out.status.success(), "stderr: {}", stderr_str(&out));
    assert!(stdout_str(&out).contains("Imported existing codex instructions"));

    let agreements = fs::read_to_string(home.join(".config/kith/agreements.md")).unwrap();
    assert_eq!(agreements, custom_rules);
    // Source file untouched by init.
    assert_eq!(fs::read_to_string(&codex_path).unwrap(), custom_rules);
}

#[test]
fn doctor_distinguishes_outdated_source_from_external_tampering_and_install_fails_closed() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();

    assert!(run_kith(home, &["init"]).status.success());
    assert!(run_kith(home, &["install", "--apply"]).status.success());
    assert!(run_kith(home, &["doctor"]).status.success());

    // Case 1: Editing user text OUTSIDE the managed block stays OK.
    let claude_path = home.join(".claude/CLAUDE.md");
    let claude_content = fs::read_to_string(&claude_path).unwrap();
    fs::write(
        &claude_path,
        format!("# Added personal note\n\n{claude_content}"),
    )
    .unwrap();
    assert!(run_kith(home, &["doctor"]).status.success());

    // Case 2: Editing source config makes doctor report `outdated` (not `tampered`).
    let id_path = home.join(".config/kith/identity.md");
    fs::write(&id_path, "# Identity\n\nUpdated persona text.\n").unwrap();
    let doc_outdated = run_kith(home, &["doctor", "--json"]);
    assert!(!doc_outdated.status.success());
    let json: serde_json::Value = serde_json::from_slice(&doc_outdated.stdout).unwrap();
    assert_eq!(json["ok"], false);
    assert_eq!(json["targets"][0]["health"], "outdated");

    // Normal `install --apply` updates outdated files cleanly.
    assert!(run_kith(home, &["install", "--apply"]).status.success());
    assert!(run_kith(home, &["doctor"]).status.success());

    // Case 3: Externally editing INSIDE the managed block triggers `tampered` and blocks install.
    let codex_path = home.join(".codex/AGENTS.md");
    let tampered = fs::read_to_string(&codex_path)
        .unwrap()
        .replace("Updated persona text.", "ROGUE EDIT");
    fs::write(&codex_path, tampered).unwrap();

    let doc_tampered = run_kith(home, &["doctor", "--json"]);
    assert!(!doc_tampered.status.success());
    let json: serde_json::Value = serde_json::from_slice(&doc_tampered.stdout).unwrap();
    assert_eq!(json["targets"][0]["health"], "tampered");

    // Refuses silent overwrite without `--adopt`.
    let blocked = run_kith(home, &["install", "--apply"]);
    assert!(!blocked.status.success());
    assert!(stderr_str(&blocked).contains("edited externally"));

    // Explicit `--adopt` recovers cleanly.
    let adopted = run_kith(home, &["install", "--adopt", "--apply"]);
    assert!(adopted.status.success(), "stderr: {}", stderr_str(&adopted));
    assert!(run_kith(home, &["doctor"]).status.success());
}

#[test]
fn overlays_compose_deterministically_and_enforce_trust_boundary() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();

    assert!(
        run_kith(home, &["init", "--preset", "minimal"])
            .status
            .success()
    );

    // Create a valid content-only overlay with an extra profile and extra agreement.
    let overlay_dir = tmp.path().join("private-overlay");
    fs::create_dir_all(overlay_dir.join("profiles")).unwrap();
    fs::write(
        overlay_dir.join("agreements.md"),
        "## Private rules\n\n- Keep private repo URLs out of public docs.\n",
    )
    .unwrap();
    fs::write(
        overlay_dir.join("profiles/security.md"),
        "# Security profile\n\nAudit auth boundaries carefully.\n",
    )
    .unwrap();

    let explain = run_kith(
        home,
        &[
            "render",
            "--overlay",
            overlay_dir.to_str().unwrap(),
            "--explain",
        ],
    );
    assert!(explain.status.success(), "stderr: {}", stderr_str(&explain));
    let txt = stdout_str(&explain);
    assert!(txt.contains("base -> overlay:"));
    assert!(txt.contains("security"));

    // Duplicate profile without `allow_profile_override = true` must fail closed.
    fs::write(
        overlay_dir.join("profiles/coder.md"),
        "# Conflicting coder profile\n",
    )
    .unwrap();
    let dup = run_kith(
        home,
        &["render", "--overlay", overlay_dir.to_str().unwrap()],
    );
    assert!(!dup.status.success());
    assert!(stderr_str(&dup).contains("duplicate profile 'coder'"));
    fs::remove_file(overlay_dir.join("profiles/coder.md")).unwrap();

    // Overlay carrying a nested `kith.toml` must fail closed (trust boundary).
    fs::write(overlay_dir.join("kith.toml"), "schema = 1\n").unwrap();
    let nested = run_kith(
        home,
        &["render", "--overlay", overlay_dir.to_str().unwrap()],
    );
    assert!(!nested.status.success());
    assert!(stderr_str(&nested).contains("content-only"));
}

#[test]
fn antigravity_24kb_cap_fails_closed() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();

    assert!(run_kith(home, &["init"]).status.success());
    // Write 25 KB of agreements to exceed Antigravity's 24,000-byte limit.
    let huge = format!("# Huge agreements\n\n{}\n", "a".repeat(25_000));
    fs::write(home.join(".config/kith/agreements.md"), huge).unwrap();

    let out = run_kith(home, &["install", "--apply"]);
    assert!(!out.status.success());
    assert!(stderr_str(&out).contains("Antigravity rule cap exceeded"));
}

#[test]
fn codex_override_and_t3_contracts_detected_by_doctor() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();

    assert!(run_kith(home, &["init"]).status.success());
    assert!(run_kith(home, &["install", "--apply"]).status.success());

    // 1. Codex AGENTS.override.md shadows AGENTS.md.
    let override_file = home.join(".codex/AGENTS.override.md");
    fs::write(&override_file, "# Shadowing override\n").unwrap();
    let doc = run_kith(home, &["doctor"]);
    assert!(!doc.status.success());
    assert!(stdout_str(&doc).contains("AGENTS.override.md shadows AGENTS.md"));
    fs::remove_file(&override_file).unwrap();
    assert!(run_kith(home, &["doctor"]).status.success());

    // 2. T3 settings.json custom homePath warning (never silently overwritten).
    let t3_state = home.join(".t3/userdata");
    fs::create_dir_all(&t3_state).unwrap();
    let custom_claude = home.join(".claude-work");
    fs::write(
        t3_state.join("settings.json"),
        serde_json::json!({
            "providerInstances": {
                "claude-work": {
                    "driver": "claudeAgent",
                    "enabled": true,
                    "config": {
                        "homePath": custom_claude.to_string_lossy()
                    }
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    let doc = run_kith(home, &["doctor"]);
    assert!(doc.status.success());
    assert!(stdout_str(&doc).contains("claude-work"));
    assert!(!custom_claude.exists());

    // 3. T3 Antigravity profile home missing AGENTS.md symlink triggers doctor failure.
    let ag_profile_cfg = t3_state.join("providers/antigravity/deadbeef1234/config");
    fs::create_dir_all(&ag_profile_cfg).unwrap();
    let doc = run_kith(home, &["doctor"]);
    assert!(!doc.status.success());
    assert!(stdout_str(&doc).contains("does not link shared AGENTS.md"));

    // Linking via `kith t3 link-antigravity --apply` resolves it on Unix (and Windows with Dev Mode).
    #[cfg(unix)]
    {
        let link_out = run_kith(home, &["t3", "link-antigravity", "--apply"]);
        assert!(
            link_out.status.success(),
            "stderr: {}",
            stderr_str(&link_out)
        );
        let doc_ok = run_kith(home, &["doctor"]);
        assert!(doc_ok.status.success(), "stdout: {}", stdout_str(&doc_ok));
    }

    // 4. T3 Codex shadow regular-file conflict is detected read-only.
    let codex_shadow = t3_state.join("providers/codex/acct2/shadow");
    fs::create_dir_all(&codex_shadow).unwrap();
    fs::write(codex_shadow.join("AGENTS.md"), "rogue regular file").unwrap();
    let doc = run_kith(home, &["doctor"]);
    assert!(!doc.status.success());
    assert!(stdout_str(&doc).contains("conflicts with T3 shadow symlink contract"));
}

#[test]
fn receipts_refuse_newer_schema_downgrade() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();

    assert!(run_kith(home, &["init"]).status.success());
    let receipts_path = home.join(".local/share/kith/receipts.json");
    fs::create_dir_all(receipts_path.parent().unwrap()).unwrap();
    fs::write(&receipts_path, r#"{"schema": 99}"#).unwrap();

    let out = run_kith(home, &["install"]);
    assert!(!out.status.success());
    assert!(stderr_str(&out).contains("newer than this kith binary"));
}

#[test]
fn kith_check_preserves_exact_exit_codes_bounds_output_and_handles_timeouts() {
    let tmp = TempDir::new().unwrap();
    let check_dir = tmp.path().join("check-logs");

    // 1. Passing command exits 0 and deletes scratch log.
    #[cfg(unix)]
    let pass_cmd = &["check", "--", "sh", "-c", "printf 'hello world\\n'"];
    #[cfg(windows)]
    let pass_cmd = &["check", "--", "cmd", "/C", "echo hello world"];

    let pass = Command::new(kith_bin())
        .env("KITH_CHECK_DIR", &check_dir)
        .args(pass_cmd)
        .output()
        .unwrap();
    assert_eq!(pass.status.code(), Some(0));
    assert!(stdout_str(&pass).contains("kith check: PASS"));
    assert!(stdout_str(&pass).contains("log=deleted"));

    // 2. Failing command preserves exact exit code (42) and keeps scratch log.
    #[cfg(unix)]
    let fail_cmd = &[
        "check",
        "--max-bytes",
        "1024",
        "--",
        "sh",
        "-c",
        "printf '\\033[31merror: boom\\033[0m\\n'; exit 42",
    ];
    #[cfg(windows)]
    let fail_cmd = &[
        "check",
        "--max-bytes",
        "1024",
        "--",
        "cmd",
        "/C",
        "echo error: boom & exit /B 42",
    ];

    let fail = Command::new(kith_bin())
        .env("KITH_CHECK_DIR", &check_dir)
        .args(fail_cmd)
        .output()
        .unwrap();
    assert_eq!(fail.status.code(), Some(42));
    let fail_out = stdout_str(&fail);
    assert!(fail_out.contains("kith check: FAIL"));
    assert!(fail_out.contains("exit=42"));
    assert!(fail_out.contains("error: boom"));
    assert!(!fail_out.contains("\x1b[31m"));

    // 3. Missing command exits 127.
    let missing = Command::new(kith_bin())
        .env("KITH_CHECK_DIR", &check_dir)
        .args(["check", "--", "definitely-nonexistent-kith-binary-xyz"])
        .output()
        .unwrap();
    assert_eq!(missing.status.code(), Some(127));

    // 4. Timeout kills process tree and exits 124.
    #[cfg(unix)]
    let slow_cmd = &["check", "--timeout", "0.3", "--", "sh", "-c", "sleep 30"];
    #[cfg(windows)]
    let slow_cmd = &[
        "check",
        "--timeout",
        "0.5",
        "--",
        "powershell",
        "-NoProfile",
        "-Command",
        "Start-Sleep -Seconds 30",
    ];

    let timed = Command::new(kith_bin())
        .env("KITH_CHECK_DIR", &check_dir)
        .args(slow_cmd)
        .output()
        .unwrap();
    assert_eq!(timed.status.code(), Some(124));
    assert!(stdout_str(&timed).contains("exit=124"));
}

#[test]
fn per_runtime_profile_scoping_and_reference_docs_work_end_to_end() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();

    assert!(
        run_kith(home, &["init", "--preset", "minimal"])
            .status
            .success()
    );

    // Add a Codex-only profile and a reference doc.
    fs::write(
        home.join(".config/kith/profiles/personal-assistant.md"),
        "# Personal assistant\n\nDirect Codex-only assistant instructions.\n",
    )
    .unwrap();
    fs::create_dir_all(home.join(".config/kith/docs")).unwrap();
    fs::write(
        home.join(".config/kith/docs/frontier-stack.md"),
        "# Frontier stack\n\nField-tested stack recommendations.\n",
    )
    .unwrap();

    // Scope `personal-assistant` strictly to `codex` in kith.toml.
    let manifest_path = home.join(".config/kith/kith.toml");
    let mut manifest = fs::read_to_string(&manifest_path).unwrap();
    manifest.push_str("\n[profiles.personal-assistant]\nruntimes = [\"codex\"]\n");
    fs::write(&manifest_path, &manifest).unwrap();

    // `render --runtime codex` includes it; `render --runtime claude` omits it.
    let render_codex = run_kith(home, &["render", "--runtime", "codex"]);
    assert!(
        render_codex.status.success(),
        "stderr: {}",
        stderr_str(&render_codex)
    );
    assert!(stdout_str(&render_codex).contains("personal-assistant"));

    let render_claude = run_kith(home, &["render", "--runtime", "claude"]);
    assert!(
        render_claude.status.success(),
        "stderr: {}",
        stderr_str(&render_claude)
    );
    assert!(!stdout_str(&render_claude).contains("personal-assistant"));

    // Install writes scoped blocks + installs `docs/frontier-stack.md`.
    let applied = run_kith(home, &["install", "--apply"]);
    assert!(applied.status.success(), "stderr: {}", stderr_str(&applied));

    let codex_installed = fs::read_to_string(home.join(".codex/AGENTS.md")).unwrap();
    let claude_installed = fs::read_to_string(home.join(".claude/CLAUDE.md")).unwrap();
    assert!(codex_installed.contains("personal-assistant"));
    assert!(!claude_installed.contains("personal-assistant"));
    assert!(
        home.join(".local/share/kith/docs/frontier-stack.md")
            .is_file()
    );

    // Doctor passes with per-runtime block hashes and reference doc receipts.
    let doc_ok = run_kith(home, &["doctor"]);
    assert!(doc_ok.status.success(), "stdout: {}", stdout_str(&doc_ok));

    // Tampering with an installed reference doc is caught by doctor.
    fs::write(
        home.join(".local/share/kith/docs/frontier-stack.md"),
        "tampered doc",
    )
    .unwrap();
    let doc_tampered = run_kith(home, &["doctor", "--json"]);
    assert!(!doc_tampered.status.success());
    let json: serde_json::Value = serde_json::from_slice(&doc_tampered.stdout).unwrap();
    assert_eq!(json["docs"][0]["health"], "tampered");

    // Uninstall with --force cleans up the doc cleanly.
    let un = run_kith(home, &["uninstall", "--force", "--apply"]);
    assert!(un.status.success(), "stderr: {}", stderr_str(&un));
    assert!(
        !home
            .join(".local/share/kith/docs/frontier-stack.md")
            .exists()
    );

    // Configuring `[profiles.nonexistent]` in kith.toml must fail closed.
    manifest.push_str("\n[profiles.nonexistent]\nruntimes = [\"codex\"]\n");
    fs::write(&manifest_path, &manifest).unwrap();
    let bad = run_kith(home, &["render"]);
    assert!(!bad.status.success());
    assert!(stderr_str(&bad).contains("profiles/nonexistent.md"));
}
