use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use tempfile::TempDir;

fn onefold_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_onefold"))
}

fn onefold_cmd() -> Command {
    let mut cmd = Command::new(onefold_bin());
    cmd.env_remove("ONEFOLD_HOME")
        .env_remove("ONEFOLD_CONFIG_DIR")
        .env_remove("ONEFOLD_DATA_DIR")
        .env_remove("ONEFOLD_T3_STATE_DIR")
        .env_remove("CODEX_HOME")
        .env_remove("CLAUDE_CONFIG_DIR")
        .env_remove("GROK_HOME")
        .env_remove("GROK_CLAUDE_AGENTS_ENABLED")
        .env_remove("GROK_CURSOR_RULES_ENABLED")
        .env_remove("OPENCODE_CONFIG_DIR")
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("OPENCODE_DISABLE_CLAUDE_CODE")
        .env_remove("OPENCODE_DISABLE_CLAUDE_CODE_PROMPT")
        .env_remove("GEMINI_HOME")
        .env_remove("PI_CODING_AGENT_DIR");
    cmd
}

fn run_onefold(home: &Path, args: &[&str]) -> Output {
    onefold_cmd()
        .arg("--home")
        .arg(home)
        .args(args)
        .output()
        .expect("failed to execute onefold binary")
}

fn stdout_str(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn stderr_str(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn seed_runtime_dirs(home: &Path, dirs: &[&str]) {
    for rel in dirs {
        fs::create_dir_all(home.join(rel)).unwrap();
    }
}

fn seed_all_runtime_dirs(home: &Path) {
    seed_runtime_dirs(
        home,
        &[
            ".codex",
            ".claude",
            ".config/opencode",
            ".gemini/config",
            ".cursor",
            ".grok",
        ],
    );
}

#[test]
fn init_examples_install_preserves_user_content_and_uninstall_restores_exact_file() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();

    let claude_path = home.join(".claude").join("CLAUDE.md");
    fs::create_dir_all(claude_path.parent().unwrap()).unwrap();
    let original_claude = "# Existing personal Claude rules\n\nKeep commits small.\n";
    fs::write(&claude_path, original_claude).unwrap();

    // 1. Init with --examples discovers existing files without modifying them.
    let init_out = run_onefold(home, &["init", "--examples"]);
    assert!(
        init_out.status.success(),
        "stderr: {}",
        stderr_str(&init_out)
    );
    assert!(stdout_str(&init_out).contains("Existing runtime instruction files discovered"));
    assert!(home.join(".config/onefold/core.md").is_file());
    assert!(
        home.join(".config/onefold/modules/engineering.md")
            .is_file()
    );
    assert!(
        home.join(".config/onefold/modules/visual/module.md")
            .is_file()
    );
    assert!(
        home.join(".config/onefold/modules/visual/references/examples.md")
            .is_file()
    );
    assert_eq!(fs::read_to_string(&claude_path).unwrap(), original_claude);

    // 2. Render --explain shows per-runtime context budget including existing unmanaged bytes.
    let explain = run_onefold(home, &["render", "--explain"]);
    assert!(explain.status.success(), "stderr: {}", stderr_str(&explain));
    let explain_txt = stdout_str(&explain);
    assert!(explain_txt.contains("per-runtime context budget:"));
    assert!(explain_txt.contains("Antigravity cap:"));
    assert!(explain_txt.contains("unmanaged="));

    // 3. Preview install makes zero writes and reports preserved user lines.
    let preview = run_onefold(home, &["install"]);
    assert!(preview.status.success(), "stderr: {}", stderr_str(&preview));
    let preview_txt = stdout_str(&preview);
    assert!(preview_txt.contains("preview — pass --apply to write"));
    assert!(preview_txt.contains("preserved 3 existing user lines (0 modified/deleted)"));
    assert_eq!(fs::read_to_string(&claude_path).unwrap(), original_claude);

    // 4. Apply install writes blocks with `inline:` axioms, preserves user text, installs modules & references.
    let applied = run_onefold(home, &["install", "--apply"]);
    assert!(applied.status.success(), "stderr: {}", stderr_str(&applied));
    let updated_claude = fs::read_to_string(&claude_path).unwrap();
    assert!(updated_claude.starts_with(original_claude.trim_end()));
    assert!(updated_claude.contains("<!-- onefold:begin -->"));
    assert!(updated_claude.contains("Prefer dense tables for repeated comparison"));
    assert!(
        home.join(".local/share/onefold/modules/engineering.md")
            .is_file()
    );
    assert!(
        home.join(".local/share/onefold/modules/visual/module.md")
            .is_file()
    );
    assert!(
        home.join(".local/share/onefold/modules/visual/references/examples.md")
            .is_file()
    );
    assert!(home.join(".local/share/onefold/backups").is_dir());

    // 5. Doctor passes cleanly.
    let doc = run_onefold(home, &["doctor"]);
    assert!(
        doc.status.success(),
        "stdout: {}\nstderr: {}",
        stdout_str(&doc),
        stderr_str(&doc)
    );
    assert!(stdout_str(&doc).contains("onefold doctor: OK"));

    // 6. Uninstall strips only onefold blocks & assets and restores original Claude file byte-identically.
    let un = run_onefold(home, &["uninstall", "--apply"]);
    assert!(un.status.success(), "stderr: {}", stderr_str(&un));
    assert_eq!(fs::read_to_string(&claude_path).unwrap(), original_claude);
    assert!(
        !home
            .join(".local/share/onefold/modules/engineering.md")
            .exists()
    );
    assert!(
        !home
            .join(".local/share/onefold/modules/visual/references/examples.md")
            .exists()
    );
}

#[test]
fn init_import_copies_existing_runtime_rules_into_core_md() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();

    let codex_path = home.join(".codex").join("AGENTS.md");
    fs::create_dir_all(codex_path.parent().unwrap()).unwrap();
    let custom_rules = "# My custom Codex core\n\n- Always benchmark before optimizing.\n";
    fs::write(&codex_path, custom_rules).unwrap();

    let out = run_onefold(home, &["init", "--import", "codex"]);
    assert!(out.status.success(), "stderr: {}", stderr_str(&out));
    assert!(stdout_str(&out).contains("Imported existing codex instructions"));

    let core = fs::read_to_string(home.join(".config/onefold/core.md")).unwrap();
    assert_eq!(core, custom_rules);
    assert_eq!(fs::read_to_string(&codex_path).unwrap(), custom_rules);
}

#[test]
fn doctor_distinguishes_outdated_source_from_external_tampering_and_install_fails_closed() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    seed_all_runtime_dirs(home);

    assert!(run_onefold(home, &["init"]).status.success());
    assert!(run_onefold(home, &["install", "--apply"]).status.success());
    assert!(run_onefold(home, &["doctor"]).status.success());

    // Editing user text OUTSIDE the managed block stays OK.
    let claude_path = home.join(".claude/CLAUDE.md");
    let claude_content = fs::read_to_string(&claude_path).unwrap();
    fs::write(
        &claude_path,
        format!("# Added personal note\n\n{claude_content}"),
    )
    .unwrap();
    assert!(run_onefold(home, &["doctor"]).status.success());

    // Editing source `core.md` makes doctor report `outdated` (not `tampered`).
    let core_path = home.join(".config/onefold/core.md");
    fs::write(&core_path, "# Core\n\nUpdated core principle.\n").unwrap();
    let doc_outdated = run_onefold(home, &["doctor", "--json"]);
    assert!(!doc_outdated.status.success());
    let json: serde_json::Value = serde_json::from_slice(&doc_outdated.stdout).unwrap();
    assert_eq!(json["ok"], false);
    assert_eq!(json["targets"][0]["health"], "outdated");

    // Normal `install --apply` updates outdated files cleanly.
    assert!(run_onefold(home, &["install", "--apply"]).status.success());
    assert!(run_onefold(home, &["doctor"]).status.success());

    // Externally editing INSIDE the managed block triggers `tampered` and blocks install.
    let codex_path = home.join(".codex/AGENTS.md");
    let tampered = fs::read_to_string(&codex_path)
        .unwrap()
        .replace("Updated core principle.", "ROGUE EDIT");
    fs::write(&codex_path, tampered).unwrap();

    let doc_tampered = run_onefold(home, &["doctor", "--json"]);
    assert!(!doc_tampered.status.success());
    let json: serde_json::Value = serde_json::from_slice(&doc_tampered.stdout).unwrap();
    assert_eq!(json["targets"][0]["health"], "tampered");

    let blocked = run_onefold(home, &["install", "--apply"]);
    assert!(!blocked.status.success());
    assert!(stderr_str(&blocked).contains("edited externally"));

    let adopted = run_onefold(home, &["install", "--adopt", "--apply"]);
    assert!(adopted.status.success(), "stderr: {}", stderr_str(&adopted));
    assert!(run_onefold(home, &["doctor"]).status.success());
}

#[test]
fn overlays_enforce_whole_module_replacement_and_trust_boundary() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();

    assert!(run_onefold(home, &["init", "--examples"]).status.success());

    // Create an overlay trying to override `visual` with its own reference file.
    let overlay_dir = tmp.path().join("private-overlay");
    fs::create_dir_all(overlay_dir.join("modules/visual/references")).unwrap();
    fs::write(
        overlay_dir.join("modules/visual/module.md"),
        "---\nwhen: Building private dashboards\ninline: Use monochrome high-contrast tables.\n---\n\n# Private visual taste\n",
    )
    .unwrap();
    fs::write(
        overlay_dir.join("modules/visual/references/private-example.md"),
        "# Private example\n",
    )
    .unwrap();

    // Without `allow_override = true`, duplicate module `visual` must fail closed.
    let dup = run_onefold(
        home,
        &["render", "--overlay", overlay_dir.to_str().unwrap()],
    );
    assert!(!dup.status.success());
    assert!(stderr_str(&dup).contains("duplicate module 'visual'"));

    // Configure overlay with `allow_override = true` in onefold.toml.
    let manifest_path = home.join(".config/onefold/onefold.toml");
    let mut manifest = fs::read_to_string(&manifest_path).unwrap();
    manifest.push_str(&format!(
        "\n[[overlays]]\npath = \"{}\"\nallow_override = true\n",
        overlay_dir.display().to_string().replace('\\', "\\\\")
    ));
    fs::write(&manifest_path, &manifest).unwrap();

    // Install: whole-module replacement installs ONLY `private-example.md`, NOT base `examples.md`.
    let applied = run_onefold(home, &["install", "--apply"]);
    assert!(applied.status.success(), "stderr: {}", stderr_str(&applied));
    assert!(
        home.join(".local/share/onefold/modules/visual/references/private-example.md")
            .is_file()
    );
    assert!(
        !home
            .join(".local/share/onefold/modules/visual/references/examples.md")
            .exists()
    );
    assert!(run_onefold(home, &["doctor"]).status.success());

    // Overlay carrying a nested `onefold.toml` must fail closed (trust boundary).
    fs::write(overlay_dir.join("onefold.toml"), "schema = 1\n").unwrap();
    let nested = run_onefold(home, &["render"]);
    assert!(!nested.status.success());
    assert!(stderr_str(&nested).contains("content-only"));
}

#[test]
fn binary_references_hash_cleanly_and_detect_tampering() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();

    assert!(run_onefold(home, &["init", "--examples"]).status.success());

    // Drop a synthetic binary PNG-like blob (with NUL and invalid UTF-8 bytes) into `references/`.
    let png_bytes: Vec<u8> = vec![
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0xFF, 0xFE,
    ];
    fs::write(
        home.join(".config/onefold/modules/visual/references/layout.png"),
        &png_bytes,
    )
    .unwrap();

    let applied = run_onefold(home, &["install", "--apply"]);
    assert!(applied.status.success(), "stderr: {}", stderr_str(&applied));
    let installed_png = home.join(".local/share/onefold/modules/visual/references/layout.png");
    assert_eq!(fs::read(&installed_png).unwrap(), png_bytes);
    assert!(run_onefold(home, &["doctor"]).status.success());

    // Tampering with the binary reference is detected by doctor.
    fs::write(&installed_png, b"corrupted").unwrap();
    let doc = run_onefold(home, &["doctor", "--json"]);
    assert!(!doc.status.success());
    let json: serde_json::Value = serde_json::from_slice(&doc.stdout).unwrap();
    let png_row = json["assets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["key"] == "visual/references/layout.png")
        .unwrap();
    assert_eq!(png_row["health"], "tampered");
    assert_eq!(png_row["is_binary"], true);
}

#[test]
fn runtime_scoping_and_onefold_why_report_matches_exclusions_and_shadowing() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    seed_runtime_dirs(home, &[".codex", ".claude"]);

    assert!(run_onefold(home, &["init", "--examples"]).status.success());

    // Add a Codex-only module via frontmatter `runtimes: [codex]`.
    fs::write(
        home.join(".config/onefold/modules/personal.md"),
        "---\nwhen: Personal calendar, email, or assistant tasks\ninline: Keep personal notes isolated from coding contexts.\nruntimes: [codex]\n---\n\n# Personal assistant\n",
    )
    .unwrap();

    assert!(run_onefold(home, &["install", "--apply"]).status.success());

    // Codex receives `personal`, Claude does not.
    assert!(
        fs::read_to_string(home.join(".codex/AGENTS.md"))
            .unwrap()
            .contains("personal")
    );
    assert!(
        !fs::read_to_string(home.join(".claude/CLAUDE.md"))
            .unwrap()
            .contains("personal")
    );

    // `onefold why --runtime claude` matches `visual` and explicitly notes `personal` was excluded.
    let why = run_onefold(
        home,
        &[
            "why",
            "--runtime",
            "claude",
            "--json",
            "restyle the settings UI layout",
        ],
    );
    assert!(why.status.success(), "stderr: {}", stderr_str(&why));
    let json: serde_json::Value = serde_json::from_slice(&why.stdout).unwrap();
    let rt = &json["runtimes"][0];
    assert_eq!(rt["runtime"], "claude");
    assert_eq!(rt["matched_modules"][0]["id"], "visual");
    assert_eq!(rt["excluded_by_runtime"], serde_json::json!(["personal"]));

    // Human output also renders cleanly and surfaces Codex override shadowing.
    fs::write(home.join(".codex/AGENTS.override.md"), "# override\n").unwrap();
    let why_codex = run_onefold(
        home,
        &["why", "--runtime", "codex", "refactor architecture"],
    );
    assert!(why_codex.status.success());
    let txt = stdout_str(&why_codex);
    assert!(txt.contains("engineering"));
    assert!(txt.contains("AGENTS.override.md shadows AGENTS.md"));
}

#[test]
fn antigravity_24kb_cap_fails_closed() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    seed_runtime_dirs(home, &[".gemini/config"]);

    assert!(run_onefold(home, &["init"]).status.success());
    let huge = format!("# Huge core\n\n{}\n", "a".repeat(25_000));
    fs::write(home.join(".config/onefold/core.md"), huge).unwrap();

    let out = run_onefold(home, &["install", "--apply"]);
    assert!(!out.status.success());
    assert!(stderr_str(&out).contains("Antigravity rule cap exceeded"));
}

#[test]
fn t3_contracts_and_receipt_downgrade_refusal_work() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    seed_all_runtime_dirs(home);

    assert!(run_onefold(home, &["init"]).status.success());
    assert!(run_onefold(home, &["install", "--apply"]).status.success());

    let t3_state = home.join(".t3/userdata");
    fs::create_dir_all(&t3_state).unwrap();

    // Custom Claude homePath warning (never silently overwritten).
    let custom_claude = home.join(".claude-work");
    fs::write(
        t3_state.join("settings.json"),
        serde_json::json!({
            "providerInstances": {
                "claude-work": {
                    "driver": "claudeAgent",
                    "enabled": true,
                    "config": { "homePath": custom_claude.to_string_lossy() }
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    let doc = run_onefold(home, &["doctor"]);
    assert!(doc.status.success());
    assert!(stdout_str(&doc).contains("claude-work"));
    assert!(!custom_claude.exists());

    // T3 Antigravity unlinked home triggers doctor failure, resolved by `link-antigravity --apply`.
    let ag_profile_cfg = t3_state.join("providers/antigravity/deadbeef1234/config");
    fs::create_dir_all(&ag_profile_cfg).unwrap();
    let doc = run_onefold(home, &["doctor"]);
    assert!(!doc.status.success());
    assert!(stdout_str(&doc).contains("does not link shared AGENTS.md"));

    #[cfg(unix)]
    {
        let link_out = run_onefold(home, &["t3", "link-antigravity", "--apply"]);
        assert!(
            link_out.status.success(),
            "stderr: {}",
            stderr_str(&link_out)
        );
        assert!(run_onefold(home, &["doctor"]).status.success());
    }

    // T3 Codex shadow regular-file conflict is detected read-only.
    let codex_shadow = t3_state.join("providers/codex/acct2/shadow");
    fs::create_dir_all(&codex_shadow).unwrap();
    fs::write(codex_shadow.join("AGENTS.md"), "rogue regular file").unwrap();
    let doc = run_onefold(home, &["doctor"]);
    assert!(!doc.status.success());
    assert!(stdout_str(&doc).contains("conflicts with T3 shadow symlink contract"));

    // Receipt downgrade refusal.
    let receipts_path = home.join(".local/share/onefold/receipts.json");
    fs::write(&receipts_path, r#"{"schema": 99}"#).unwrap();
    let out = run_onefold(home, &["install"]);
    assert!(!out.status.success());
    assert!(stderr_str(&out).contains("newer than this onefold binary"));
}

#[test]
fn presence_gating_and_host_toml_serve_heterogeneous_machines_from_one_shared_repo() {
    let tmp = TempDir::new().unwrap();
    let shared_repo = tmp.path().join("shared-onefold-repo");
    fs::create_dir_all(shared_repo.join("modules")).unwrap();
    fs::write(
        shared_repo.join("onefold.toml"),
        "schema = 1\nruntimes = [\"codex\", \"claude\", \"opencode\", \"antigravity\", \"grok\"]\n",
    )
    .unwrap();
    fs::write(
        shared_repo.join("core.md"),
        "# Shared Core\n\nBe concise.\n",
    )
    .unwrap();
    fs::write(
        shared_repo.join("modules/engineering.md"),
        "---\nwhen: Reviewing code\ninline: Keep functions cohesive.\n---\n\n# Engineering\n",
    )
    .unwrap();

    // Host A: headless Linux server with only Codex and Claude present, zero host.toml.
    let host_a = tmp.path().join("host-a");
    seed_runtime_dirs(&host_a, &[".codex", ".claude"]);
    let apply_a = onefold_cmd()
        .args(["--home", host_a.to_str().unwrap()])
        .args(["--config-dir", shared_repo.to_str().unwrap()])
        .args(["install", "--apply"])
        .output()
        .unwrap();
    assert!(apply_a.status.success(), "stderr: {}", stderr_str(&apply_a));
    assert!(host_a.join(".codex/AGENTS.md").is_file());
    assert!(host_a.join(".claude/CLAUDE.md").is_file());
    assert!(!host_a.join(".grok").exists());
    assert!(!host_a.join(".config/opencode").exists());
    assert!(!host_a.join(".gemini").exists());

    let doc_a = onefold_cmd()
        .args(["--home", host_a.to_str().unwrap()])
        .args(["--config-dir", shared_repo.to_str().unwrap()])
        .args(["doctor", "--json"])
        .output()
        .unwrap();
    assert!(doc_a.status.success(), "stderr: {}", stderr_str(&doc_a));
    let json_a: serde_json::Value = serde_json::from_slice(&doc_a.stdout).unwrap();
    assert_eq!(json_a["ok"], true);
    assert_eq!(json_a["next_action"], "none");
    assert_eq!(json_a["local_override_active"], false);
    assert_eq!(json_a["targets"].as_array().unwrap().len(), 2);
    assert_eq!(json_a["skipped_runtimes"].as_array().unwrap().len(), 3);

    // Host B: work laptop with Codex + Claude + Antigravity + local work overlay via host.toml.
    let host_b = tmp.path().join("host-b");
    seed_runtime_dirs(&host_b, &[".codex", ".claude", ".gemini/config"]);
    let work_overlay = host_b.join("work-onefold");
    fs::create_dir_all(work_overlay.join("modules")).unwrap();
    fs::write(
        work_overlay.join("modules/work.md"),
        "---\nwhen: Deploying work services\n---\n\n# Work rules\n",
    )
    .unwrap();
    let host_b_data = host_b.join(".local/share/onefold");
    fs::create_dir_all(&host_b_data).unwrap();
    fs::write(
        host_b_data.join("host.toml"),
        "overlays = [\"~/work-onefold\"]\n",
    )
    .unwrap();

    let apply_b = onefold_cmd()
        .args(["--home", host_b.to_str().unwrap()])
        .args(["--config-dir", shared_repo.to_str().unwrap()])
        .args(["install", "--apply"])
        .output()
        .unwrap();
    assert!(apply_b.status.success(), "stderr: {}", stderr_str(&apply_b));
    assert!(
        fs::read_to_string(host_b.join(".gemini/config/AGENTS.md"))
            .unwrap()
            .contains("work")
    );

    let doc_b = onefold_cmd()
        .args(["--home", host_b.to_str().unwrap()])
        .args(["--config-dir", shared_repo.to_str().unwrap()])
        .args(["doctor", "--json"])
        .output()
        .unwrap();
    assert!(doc_b.status.success(), "stderr: {}", stderr_str(&doc_b));
    let json_b: serde_json::Value = serde_json::from_slice(&doc_b.stdout).unwrap();
    assert_eq!(json_b["ok"], true);
    assert_eq!(json_b["local_override_active"], true);
    assert_eq!(json_b["targets"].as_array().unwrap().len(), 3);

    // Heterogeneous hosts share identical `base_input_sha256` & `layers[0].sha256`,
    // even though their effective `input_sha256` and `block_sha256` differ!
    assert_eq!(json_a["base_input_sha256"], json_b["base_input_sha256"]);
    assert_eq!(json_a["layers"][0]["sha256"], json_b["layers"][0]["sha256"]);
    assert_ne!(json_a["input_sha256"], json_b["input_sha256"]);
    assert_ne!(json_a["block_sha256"], json_b["block_sha256"]);

    // Overlay containing `host.toml` must fail closed.
    fs::write(work_overlay.join("host.toml"), "runtimes = [\"codex\"]\n").unwrap();
    let bad_overlay = onefold_cmd()
        .args(["--home", host_b.to_str().unwrap()])
        .args(["--config-dir", shared_repo.to_str().unwrap()])
        .args(["doctor", "--json"])
        .output()
        .unwrap();
    assert_eq!(bad_overlay.status.code(), Some(2));
    let err_json: serde_json::Value = serde_json::from_slice(&bad_overlay.stdout).unwrap();
    assert_eq!(err_json["ok"], false);
    assert_eq!(err_json["error"]["kind"], "overlay");
}

#[test]
fn runtime_retirement_unattended_gate_and_next_action_work() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    seed_runtime_dirs(home, &[".codex", ".claude"]);

    let claude_path = home.join(".claude/CLAUDE.md");
    fs::write(&claude_path, "# My local Claude note\n").unwrap();

    assert!(run_onefold(home, &["init", "--examples"]).status.success());
    assert!(run_onefold(home, &["install", "--apply"]).status.success());

    // Safe core.md edit => doctor reports `next_action = "install"`, and `--unattended` succeeds!
    fs::write(
        home.join(".config/onefold/core.md"),
        "# Updated core\n\nStill lean.\n",
    )
    .unwrap();
    let doc_outdated = run_onefold(home, &["doctor", "--json"]);
    assert_eq!(doc_outdated.status.code(), Some(1));
    let json_out: serde_json::Value = serde_json::from_slice(&doc_outdated.stdout).unwrap();
    assert_eq!(json_out["next_action"], "install");

    let unattended_ok = run_onefold(home, &["install", "--apply", "--unattended"]);
    assert!(
        unattended_ok.status.success(),
        "stderr: {}",
        stderr_str(&unattended_ok)
    );
    assert!(run_onefold(home, &["doctor"]).status.success());

    // Now skip `claude` via host.toml => doctor flags retired_targets + `next_action = "review"`.
    fs::write(
        home.join(".local/share/onefold/host.toml"),
        "skip_runtimes = [\"claude\"]\n",
    )
    .unwrap();
    let doc_retired = run_onefold(home, &["doctor", "--json"]);
    assert_eq!(doc_retired.status.code(), Some(1));
    let json_ret: serde_json::Value = serde_json::from_slice(&doc_retired.stdout).unwrap();
    assert_eq!(json_ret["next_action"], "review");
    assert_eq!(json_ret["retired_targets"][0]["runtime"], "claude");
    assert_eq!(json_ret["retired_targets"][0]["health"], "orphaned");

    // `--unattended` refuses the retirement and leaves CLAUDE.md untouched.
    let refused = run_onefold(home, &["install", "--apply", "--unattended"]);
    assert!(!refused.status.success());
    assert!(stderr_str(&refused).contains("refusing retirements in --unattended mode"));
    assert!(
        fs::read_to_string(&claude_path)
            .unwrap()
            .contains("<!-- onefold:begin -->")
    );

    // Interactive `install --apply` strips the onefold block while preserving the user's note.
    let retired = run_onefold(home, &["install", "--apply"]);
    assert!(retired.status.success(), "stderr: {}", stderr_str(&retired));
    assert_eq!(
        fs::read_to_string(&claude_path).unwrap(),
        "# My local Claude note\n"
    );

    let doc_clean = run_onefold(home, &["doctor", "--json"]);
    assert!(doc_clean.status.success());
    let json_clean: serde_json::Value = serde_json::from_slice(&doc_clean.stdout).unwrap();
    assert_eq!(json_clean["ok"], true);
    assert_eq!(json_clean["next_action"], "none");
    assert!(json_clean["retired_targets"].as_array().unwrap().is_empty());
}

#[test]
fn module_shape_swap_removes_old_physical_file() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    seed_runtime_dirs(home, &[".codex"]);

    assert!(run_onefold(home, &["init"]).status.success());
    fs::write(
        home.join(".config/onefold/modules/notes.md"),
        "---\nwhen: Taking notes\n---\n\n# Notes v1\n",
    )
    .unwrap();
    assert!(run_onefold(home, &["install", "--apply"]).status.success());
    let old_file = home.join(".local/share/onefold/modules/notes.md");
    assert!(old_file.is_file());

    // Convert `notes.md` -> `notes/module.md`.
    fs::remove_file(home.join(".config/onefold/modules/notes.md")).unwrap();
    fs::create_dir_all(home.join(".config/onefold/modules/notes")).unwrap();
    fs::write(
        home.join(".config/onefold/modules/notes/module.md"),
        "---\nwhen: Taking notes\n---\n\n# Notes v2 folder\n",
    )
    .unwrap();

    // Unattended refuses because old shape file must be removed.
    let refused = run_onefold(home, &["install", "--apply", "--unattended"]);
    assert!(!refused.status.success());

    // Interactive install removes old `notes.md` and writes `notes/module.md`.
    let applied = run_onefold(home, &["install", "--apply"]);
    assert!(applied.status.success(), "stderr: {}", stderr_str(&applied));
    assert!(!old_file.exists());
    assert!(
        home.join(".local/share/onefold/modules/notes/module.md")
            .is_file()
    );
    assert!(run_onefold(home, &["doctor"]).status.success());
}

#[test]
fn forward_compat_unknown_runtimes_conflict_markers_and_json_error_envelope() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    seed_runtime_dirs(home, &[".codex"]);

    assert!(run_onefold(home, &["init"]).status.success());
    assert!(home.join(".config/onefold/.gitattributes").is_file());

    // Unknown runtime names in onefold.toml and module frontmatter warn cleanly instead of failing.
    fs::write(
        home.join(".config/onefold/onefold.toml"),
        "schema = 1\nruntimes = [\"codex\", \"future-runtime\"]\n",
    )
    .unwrap();
    fs::write(
        home.join(".config/onefold/modules/demo.md"),
        "---\nwhen: Testing future runtimes\nruntimes: [codex, future-runtime]\n---\n\n# Demo\n",
    )
    .unwrap();
    assert!(run_onefold(home, &["install", "--apply"]).status.success());

    let doc_ok = run_onefold(home, &["doctor", "--json"]);
    assert!(doc_ok.status.success(), "stderr: {}", stderr_str(&doc_ok));
    let json_ok: serde_json::Value = serde_json::from_slice(&doc_ok.stdout).unwrap();
    assert_eq!(json_ok["ok"], true);
    assert!(
        json_ok["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("future-runtime"))
    );

    // Git conflict markers in core.md fail closed with exit 2 and JSON error envelope.
    fs::write(
        home.join(".config/onefold/core.md"),
        "# Core\n<<<<<<< HEAD\nfoo\n=======\nbar\n>>>>>>> origin/main\n",
    )
    .unwrap();
    let doc_conflict = run_onefold(home, &["doctor", "--json"]);
    assert_eq!(doc_conflict.status.code(), Some(2));
    let err_conflict: serde_json::Value = serde_json::from_slice(&doc_conflict.stdout).unwrap();
    assert_eq!(err_conflict["ok"], false);
    assert!(
        err_conflict["error"]["message"]
            .as_str()
            .unwrap()
            .contains("merge-conflict marker")
    );

    // Newer manifest schema fails BEFORE strict unknown-field parsing with upgrade guidance.
    fs::write(
        home.join(".config/onefold/onefold.toml"),
        "schema = 99\nbrand_new_key = true\n",
    )
    .unwrap();
    let doc_schema = run_onefold(home, &["doctor", "--json"]);
    assert_eq!(doc_schema.status.code(), Some(2));
    let err_schema: serde_json::Value = serde_json::from_slice(&doc_schema.stdout).unwrap();
    assert!(
        err_schema["error"]["message"]
            .as_str()
            .unwrap()
            .contains("upgrade onefold")
    );
}

#[test]
fn host_toml_acknowledges_unlinked_antigravity_and_drops_stale_cross_home_receipts() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    seed_runtime_dirs(home, &[".codex", ".gemini/config"]);

    assert!(run_onefold(home, &["init"]).status.success());
    assert!(run_onefold(home, &["install", "--apply"]).status.success());

    // Simulate unlinked T3 Antigravity home on a Windows workstation without Developer Mode.
    let ag_profile_cfg = home.join(".t3/userdata/providers/antigravity/winprof/config");
    fs::create_dir_all(&ag_profile_cfg).unwrap();

    // Without host.toml opt-out, doctor truthfully reports failure.
    assert_eq!(run_onefold(home, &["doctor"]).status.code(), Some(1));

    // Explicit `[t3] link_antigravity = false` in host.toml acknowledges unlinked bridge cleanly.
    fs::write(
        home.join(".local/share/onefold/host.toml"),
        "[t3]\nlink_antigravity = false\n",
    )
    .unwrap();
    assert!(run_onefold(home, &["install", "--apply"]).status.success());
    let doc = run_onefold(home, &["doctor", "--json"]);
    assert!(doc.status.success(), "stdout: {}", stdout_str(&doc));
    let json: serde_json::Value = serde_json::from_slice(&doc.stdout).unwrap();
    assert_eq!(json["ok"], true);
    assert!(json["t3_findings"].as_array().unwrap().iter().any(|s| {
        s.as_str()
            .unwrap_or("")
            .contains("acknowledged by host.toml")
    }));

    // Inject a stale cross-home receipt (e.g. copied from another machine / renamed user).
    let receipts_path = home.join(".local/share/onefold/receipts.json");
    let mut store: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&receipts_path).unwrap()).unwrap();
    let foreign_path = tmp.path().join("other-user/.codex/AGENTS.md");
    store["targets"].as_object_mut().unwrap().insert(
        foreign_path.to_string_lossy().to_string(),
        serde_json::json!({
            "runtime": "codex",
            "block_sha256": "deadbeef",
            "input_sha256": "deadbeef"
        }),
    );
    fs::write(
        &receipts_path,
        serde_json::to_string_pretty(&store).unwrap(),
    )
    .unwrap();

    let doc_stale = run_onefold(home, &["doctor", "--json"]);
    assert_eq!(doc_stale.status.code(), Some(1));
    let stale_json: serde_json::Value = serde_json::from_slice(&doc_stale.stdout).unwrap();
    assert_eq!(stale_json["retired_targets"][0]["health"], "orphaned");

    // Interactive install drops the stale receipt without touching the foreign path.
    assert!(run_onefold(home, &["install", "--apply"]).status.success());
    assert!(run_onefold(home, &["doctor"]).status.success());
    assert!(!foreign_path.exists());
}

#[test]
fn frontmatter_reserved_onefold_markers_are_rejected_fail_closed() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    seed_runtime_dirs(home, &[".codex"]);

    assert!(run_onefold(home, &["init"]).status.success());
    fs::write(
        home.join(".config/onefold/modules/bad.md"),
        "---\nwhen: Normal trigger\ninline: Inject <!-- onefold:end --> marker\n---\n\n# Bad\n",
    )
    .unwrap();

    let render = run_onefold(home, &["render", "--json"]);
    assert_eq!(render.status.code(), Some(1));
    let json: serde_json::Value = serde_json::from_slice(&render.stdout).unwrap();
    assert_eq!(json["ok"], false);
    assert_eq!(json["error"]["kind"], "config");
    assert!(
        json["error"]["message"]
            .as_str()
            .unwrap()
            .contains("reserved onefold markers")
    );
    // Ensure nothing was written to dotfiles.
    assert!(!home.join(".codex/AGENTS.md").exists());
}

#[test]
fn why_surfaces_tampered_module_asset_health_and_provenance() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    seed_runtime_dirs(home, &[".claude"]);

    assert!(run_onefold(home, &["init", "--examples"]).status.success());
    assert!(run_onefold(home, &["install", "--apply"]).status.success());

    // Tamper with the installed visual module body while keeping CLAUDE.md intact.
    let installed_visual = home.join(".local/share/onefold/modules/visual/module.md");
    fs::write(&installed_visual, "ROGUE INSTALLED CONTENT\n").unwrap();

    let why = run_onefold(
        home,
        &["why", "--runtime", "claude", "--json", "restyle UI layout"],
    );
    assert!(why.status.success(), "stderr: {}", stderr_str(&why));
    let json: serde_json::Value = serde_json::from_slice(&why.stdout).unwrap();
    assert_eq!(json["command"], "why");
    assert_eq!(json["matching_mode"], "heuristic");
    assert_eq!(json["ok"], false);

    let visual = json["runtimes"][0]["matched_modules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == "visual")
        .expect("visual module should match");
    assert_eq!(visual["asset_health"], "tampered");
    assert_eq!(visual["layer"], "base");
    assert!(
        visual["source_path"]
            .as_str()
            .unwrap()
            .ends_with("module.md")
    );
    assert!(
        json["runtimes"][0]["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("tampered"))
    );
}

#[test]
fn init_force_protects_and_backs_up_existing_core_md() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();

    let core_path = home.join(".config/onefold/core.md");
    fs::create_dir_all(core_path.parent().unwrap()).unwrap();
    let hand_authored = "# Hand-authored core\n\nDo not lose this.\n";
    fs::write(&core_path, hand_authored).unwrap();

    // Without --force, existing core.md refuses overwrite even if onefold.toml is absent.
    let refused = run_onefold(home, &["init", "--json"]);
    assert_eq!(refused.status.code(), Some(1));
    let refused_json: serde_json::Value = serde_json::from_slice(&refused.stdout).unwrap();
    assert_eq!(refused_json["ok"], false);
    assert_eq!(refused_json["error"]["kind"], "config");
    assert_eq!(fs::read_to_string(&core_path).unwrap(), hand_authored);

    // With --force, core.md is backed up under backups/ before overwriting.
    let forced = run_onefold(home, &["init", "--force", "--json"]);
    assert!(forced.status.success(), "stdout: {}", stdout_str(&forced));
    let forced_json: serde_json::Value = serde_json::from_slice(&forced.stdout).unwrap();
    assert_eq!(forced_json["ok"], true);
    let backups = forced_json["backed_up_files"].as_array().unwrap();
    assert_eq!(backups.len(), 1);
    let backup_path = PathBuf::from(backups[0].as_str().unwrap());
    assert_eq!(fs::read_to_string(&backup_path).unwrap(), hand_authored);
}

#[test]
fn unreceipted_asset_requires_adopt_and_uninstall_preflights_assets_before_mutating_targets() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    seed_runtime_dirs(home, &[".codex"]);

    assert!(run_onefold(home, &["init", "--examples"]).status.success());

    // Place an unreceipted file at the future installed asset path.
    let rogue_asset = home.join(".local/share/onefold/modules/writing.md");
    fs::create_dir_all(rogue_asset.parent().unwrap()).unwrap();
    fs::write(&rogue_asset, "unreceipted file\n").unwrap();

    // Normal install must fail closed on unreceipted asset (matching doctor).
    let blocked = run_onefold(home, &["install", "--apply", "--json"]);
    assert_eq!(blocked.status.code(), Some(1));
    let blocked_json: serde_json::Value = serde_json::from_slice(&blocked.stdout).unwrap();
    assert_eq!(blocked_json["error"]["kind"], "ownership_conflict");
    assert!(
        blocked_json["error"]["message"]
            .as_str()
            .unwrap()
            .contains("no ownership receipt")
    );

    // Adopting installs cleanly.
    assert!(
        run_onefold(home, &["install", "--adopt", "--apply"])
            .status
            .success()
    );
    let codex_file = home.join(".codex/AGENTS.md");
    let codex_before = fs::read_to_string(&codex_file).unwrap();

    // Tamper ONLY with an installed asset, then run uninstall --apply without --force:
    // preflight must fail BEFORE removing/modifying ~/.codex/AGENTS.md.
    fs::write(&rogue_asset, "externally modified asset\n").unwrap();
    let un = run_onefold(home, &["uninstall", "--apply", "--json"]);
    assert_eq!(un.status.code(), Some(1));
    let un_json: serde_json::Value = serde_json::from_slice(&un.stdout).unwrap();
    assert_eq!(un_json["error"]["kind"], "ownership_conflict");
    assert_eq!(
        fs::read_to_string(&codex_file).unwrap(),
        codex_before,
        "target file must remain untouched when uninstall preflight fails on an asset"
    );
}

#[test]
fn global_json_parity_and_install_diff_cover_all_commands() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    seed_runtime_dirs(home, &[".codex", ".claude"]);

    // 1. init --examples --json (also verifies shared-source modules/onefold.md compiles cleanly).
    let init = run_onefold(home, &["--json", "init", "--examples"]);
    assert!(init.status.success(), "stdout: {}", stdout_str(&init));
    let init_json: serde_json::Value = serde_json::from_slice(&init.stdout).unwrap();
    assert_eq!(init_json["report_schema"], 1);
    assert_eq!(init_json["command"], "init");
    assert_eq!(init_json["ok"], true);
    assert!(home.join(".config/onefold/modules/onefold.md").is_file());

    // 2. render --json and render --explain --json
    let render_block = run_onefold(home, &["render", "--runtime", "codex", "--json"]);
    assert!(render_block.status.success());
    let rb_json: serde_json::Value = serde_json::from_slice(&render_block.stdout).unwrap();
    assert_eq!(rb_json["command"], "render");
    assert_eq!(rb_json["mode"], "block");
    assert_eq!(rb_json["runtime"], "codex");
    assert!(
        rb_json["content"]
            .as_str()
            .unwrap()
            .contains("<!-- onefold:begin -->")
    );

    let explain = run_onefold(home, &["render", "--explain", "--json"]);
    assert!(explain.status.success());
    let ex_json: serde_json::Value = serde_json::from_slice(&explain.stdout).unwrap();
    assert_eq!(ex_json["command"], "render");
    assert_eq!(ex_json["mode"], "explain");
    assert!(ex_json["config_dir"].is_string());
    assert!(
        ex_json["modules"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["id"] == "onefold" && m["source_path"].is_string())
    );

    // 3. install preview --json & apply --json
    let preview = run_onefold(home, &["install", "--json"]);
    assert!(preview.status.success());
    let prev_json: serde_json::Value = serde_json::from_slice(&preview.stdout).unwrap();
    assert_eq!(prev_json["command"], "install");
    assert_eq!(prev_json["applied"], false);
    assert_eq!(prev_json["has_changes"], true);
    assert_eq!(prev_json["targets"].as_array().unwrap().len(), 2);

    let applied = run_onefold(home, &["install", "--apply", "--json"]);
    assert!(applied.status.success());
    let app_json: serde_json::Value = serde_json::from_slice(&applied.stdout).unwrap();
    assert_eq!(app_json["applied"], true);
    assert_eq!(app_json["ok"], true);

    // 4. Clean diff exits 0; tampering triggers exit 1 while still emitting the full diff JSON.
    let clean_diff = run_onefold(home, &["install", "--diff", "--json"]);
    assert_eq!(clean_diff.status.code(), Some(0));
    let clean_diff_json: serde_json::Value = serde_json::from_slice(&clean_diff.stdout).unwrap();
    assert_eq!(clean_diff_json["ok"], true);
    assert_eq!(clean_diff_json["has_conflicts"], false);

    let codex_path = home.join(".codex/AGENTS.md");
    let tampered = fs::read_to_string(&codex_path)
        .unwrap()
        .replace("Core context", "TAMPERED HEADER");
    fs::write(&codex_path, tampered).unwrap();

    let diff = run_onefold(home, &["install", "--diff", "--json"]);
    assert_eq!(diff.status.code(), Some(1), "stdout: {}", stdout_str(&diff));
    let diff_json: serde_json::Value = serde_json::from_slice(&diff.stdout).unwrap();
    assert_eq!(diff_json["command"], "install");
    assert_eq!(diff_json["mode"], "diff");
    assert_eq!(diff_json["ok"], false);
    assert_eq!(diff_json["has_conflicts"], true);
    let codex_diff = diff_json["targets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["runtime"] == "codex")
        .unwrap();
    assert_eq!(codex_diff["status"], "tampered_conflict");
    assert!(
        codex_diff["diff"]
            .as_str()
            .unwrap()
            .contains("-# TAMPERED HEADER")
    );
    assert!(
        codex_diff["diff"]
            .as_str()
            .unwrap()
            .contains("+# Core context")
    );

    // 5. t3 link-antigravity --json (empty state cleanly returns typed JSON).
    let t3_out = run_onefold(home, &["t3", "link-antigravity", "--json"]);
    assert!(t3_out.status.success());
    let t3_json: serde_json::Value = serde_json::from_slice(&t3_out.stdout).unwrap();
    assert_eq!(t3_json["command"], "t3.link-antigravity");
    assert_eq!(t3_json["ok"], true);
    assert!(t3_json["actions"].as_array().unwrap().is_empty());

    // Malformed onefold.toml must fail t3 link-antigravity instead of silently falling back.
    let manifest_path = home.join(".config/onefold/onefold.toml");
    let good_manifest = fs::read_to_string(&manifest_path).unwrap();
    fs::write(&manifest_path, "not valid toml ===\n").unwrap();
    let t3_bad = run_onefold(home, &["t3", "link-antigravity", "--json"]);
    assert_eq!(t3_bad.status.code(), Some(1));
    let t3_bad_json: serde_json::Value = serde_json::from_slice(&t3_bad.stdout).unwrap();
    assert_eq!(t3_bad_json["ok"], false);
    assert_eq!(t3_bad_json["error"]["kind"], "toml");
    fs::write(&manifest_path, good_manifest).unwrap();

    // 6. uninstall --force --json (preview then apply).
    let un_prev = run_onefold(home, &["uninstall", "--force", "--json"]);
    assert!(un_prev.status.success());
    let un_prev_json: serde_json::Value = serde_json::from_slice(&un_prev.stdout).unwrap();
    assert_eq!(un_prev_json["command"], "uninstall");
    assert_eq!(un_prev_json["applied"], false);
    assert_eq!(un_prev_json["has_changes"], true);

    let un_app = run_onefold(home, &["uninstall", "--force", "--apply", "--json"]);
    assert!(un_app.status.success());
    let un_app_json: serde_json::Value = serde_json::from_slice(&un_app.stdout).unwrap();
    assert_eq!(un_app_json["applied"], true);
    assert_eq!(un_app_json["ok"], true);
}

#[test]
fn render_explain_reports_measurement_error_on_non_utf8_target() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    seed_runtime_dirs(home, &[".gemini/config"]);

    assert!(run_onefold(home, &["init"]).status.success());
    fs::write(home.join(".gemini/config/AGENTS.md"), [0xFF, 0xFE, 0x00]).unwrap();

    let explain = run_onefold(
        home,
        &["render", "--explain", "--runtime", "antigravity", "--json"],
    );
    assert!(explain.status.success());
    let json: serde_json::Value = serde_json::from_slice(&explain.stdout).unwrap();
    let row = &json["budgets"][0];
    assert_eq!(row["runtime"], "antigravity");
    assert!(
        row["measurement_error"]
            .as_str()
            .unwrap()
            .contains("not valid UTF-8")
    );
    assert!(row.get("antigravity_headroom").is_none());
}

#[cfg(unix)]
#[test]
fn broken_pipe_exits_cleanly_without_aborting() {
    use std::process::Stdio;

    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    seed_all_runtime_dirs(home);
    assert!(run_onefold(home, &["init", "--examples"]).status.success());

    let mut child = onefold_cmd()
        .arg("--home")
        .arg(home)
        .args(["render", "--explain", "--json"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn onefold");

    // Immediately close the reader end of stdout to trigger EPIPE.
    drop(child.stdout.take());
    let out = child.wait_with_output().expect("wait onefold");
    assert!(
        out.status.success(),
        "expected clean exit on broken pipe, got {:?}, stderr: {}",
        out.status,
        stderr_str(&out)
    );
}

#[test]
fn init_examples_protects_existing_modules_and_usage_errors_honor_json_flag() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();

    // Hand-authored module without onefold.toml must not be clobbered by `init --examples`.
    let writing_mod = home.join(".config/onefold/modules/writing.md");
    fs::create_dir_all(writing_mod.parent().unwrap()).unwrap();
    let custom_writing = "---\nwhen: Custom\n---\n\n# My personal writing rules\n";
    fs::write(&writing_mod, custom_writing).unwrap();

    let blocked = run_onefold(home, &["init", "--examples", "--json"]);
    assert_eq!(blocked.status.code(), Some(1));
    let blocked_json: serde_json::Value = serde_json::from_slice(&blocked.stdout).unwrap();
    assert_eq!(blocked_json["ok"], false);
    assert_eq!(fs::read_to_string(&writing_mod).unwrap(), custom_writing);

    // With --force, existing starter module is backed up before overwriting.
    let forced = run_onefold(home, &["init", "--examples", "--force", "--json"]);
    assert!(forced.status.success(), "stdout: {}", stdout_str(&forced));
    let forced_json: serde_json::Value = serde_json::from_slice(&forced.stdout).unwrap();
    let backups = forced_json["backed_up_files"].as_array().unwrap();
    assert_eq!(backups.len(), 1);
    let backup_path = PathBuf::from(backups[0].as_str().unwrap());
    assert_eq!(fs::read_to_string(&backup_path).unwrap(), custom_writing);

    // Invalid CLI flag with --json emits structured JSON usage error on stdout with exit 2.
    let usage = run_onefold(home, &["--json", "install", "--not-a-real-flag"]);
    assert_eq!(usage.status.code(), Some(2));
    let usage_json: serde_json::Value = serde_json::from_slice(&usage.stdout).unwrap();
    assert_eq!(usage_json["ok"], false);
    assert_eq!(usage_json["error"]["kind"], "usage");
}

#[cfg(unix)]
#[test]
fn reference_symlink_cycle_and_symlinked_root_fail_closed() {
    use std::os::unix::fs::symlink;

    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    seed_runtime_dirs(home, &[".codex"]);
    assert!(run_onefold(home, &["init", "--examples"]).status.success());

    // Directory symlink cycle inside references/ fails closed cleanly.
    let refs_dir = home.join(".config/onefold/modules/visual/references");
    symlink(&refs_dir, refs_dir.join("loop")).unwrap();
    let render = run_onefold(home, &["render", "--json"]);
    assert_eq!(render.status.code(), Some(1));
    let json: serde_json::Value = serde_json::from_slice(&render.stdout).unwrap();
    assert_eq!(json["ok"], false);
    assert_eq!(json["error"]["kind"], "unsafe_path");
    assert!(json["error"]["message"].as_str().unwrap().contains("cycle"));
    fs::remove_file(refs_dir.join("loop")).unwrap();

    // Symlinked allowed root (--home pointing to a symlink) fails closed on target access.
    let real_home = tmp.path().join("real-home");
    let link_home = tmp.path().join("link-home");
    fs::create_dir_all(real_home.join(".codex")).unwrap();
    symlink(&real_home, &link_home).unwrap();
    assert!(run_onefold(&real_home, &["init"]).status.success());

    let bad = run_onefold(&link_home, &["install", "--json"]);
    assert_eq!(bad.status.code(), Some(1));
    let bad_json: serde_json::Value = serde_json::from_slice(&bad.stdout).unwrap();
    assert_eq!(bad_json["ok"], false);
    assert_eq!(bad_json["error"]["kind"], "unsafe_path");
    assert!(
        bad_json["error"]["message"]
            .as_str()
            .unwrap()
            .contains("symlink allowed root")
    );
}

#[test]
fn override_backups_conflict_hints_and_no_bogus_first_touch_backups() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    seed_runtime_dirs(home, &[".codex"]);

    assert!(run_onefold(home, &["init", "--examples"]).status.success());
    assert!(run_onefold(home, &["install", "--apply"]).status.success());

    // Codex file was created from scratch by onefold -> no first-touch backup should exist.
    let backups_dir = home.join(".local/share/onefold/backups");
    assert!(
        !backups_dir.exists() || fs::read_dir(&backups_dir).unwrap().count() == 0,
        "onefold-created file should not trigger a bogus first-touch backup"
    );

    // Edit core.md and reinstall: still no bogus first-touch backup for onefold-created file.
    fs::write(home.join(".config/onefold/core.md"), "# Core v2\n").unwrap();
    assert!(run_onefold(home, &["install", "--apply"]).status.success());
    assert!(
        !backups_dir.exists() || fs::read_dir(&backups_dir).unwrap().count() == 0,
        "second install onto onefold-created file must not create a bogus backup"
    );

    // Tamper inside managed block -> install conflict hint must mention --adopt, never --force.
    let codex_file = home.join(".codex/AGENTS.md");
    let tampered_target = fs::read_to_string(&codex_file)
        .unwrap()
        .replace("# Core v2", "# Hand Edited Core");
    fs::write(&codex_file, &tampered_target).unwrap();

    let blocked = run_onefold(home, &["install", "--json"]);
    assert_eq!(blocked.status.code(), Some(1));
    let blocked_json: serde_json::Value = serde_json::from_slice(&blocked.stdout).unwrap();
    let hint = blocked_json["error"]["hint"].as_str().unwrap();
    assert!(hint.contains("--adopt"));
    assert!(!hint.contains("--force"));

    // Adopting saves a fresh override backup with the exact hand-edited bytes.
    let adopted = run_onefold(home, &["install", "--adopt", "--apply", "--json"]);
    assert!(adopted.status.success(), "stdout: {}", stdout_str(&adopted));
    let adopted_json: serde_json::Value = serde_json::from_slice(&adopted.stdout).unwrap();
    let ob = adopted_json["override_backups"].as_array().unwrap();
    assert_eq!(ob.len(), 1);
    let saved_path = PathBuf::from(ob[0]["backup_path"].as_str().unwrap());
    assert_eq!(fs::read_to_string(&saved_path).unwrap(), tampered_target);

    // Tamper again in the same second and uninstall --force -> hint mentions --force and saves another distinct backup.
    let tampered_again = fs::read_to_string(&codex_file)
        .unwrap()
        .replace("# Core v2", "# Second Hand Edit");
    fs::write(&codex_file, &tampered_again).unwrap();

    let un_blocked = run_onefold(home, &["uninstall", "--json"]);
    assert_eq!(un_blocked.status.code(), Some(1));
    let un_blocked_json: serde_json::Value = serde_json::from_slice(&un_blocked.stdout).unwrap();
    let un_hint = un_blocked_json["error"]["hint"].as_str().unwrap();
    assert!(un_hint.contains("--force"));
    assert!(!un_hint.contains("--adopt"));

    let un_forced = run_onefold(home, &["uninstall", "--force", "--apply", "--json"]);
    assert!(
        un_forced.status.success(),
        "stdout: {}",
        stdout_str(&un_forced)
    );
    let un_forced_json: serde_json::Value = serde_json::from_slice(&un_forced.stdout).unwrap();
    let un_ob = un_forced_json["override_backups"].as_array().unwrap();
    assert_eq!(un_ob.len(), 1);
    let saved_path_2 = PathBuf::from(un_ob[0]["backup_path"].as_str().unwrap());
    assert_ne!(saved_path, saved_path_2);
    assert_eq!(fs::read_to_string(&saved_path_2).unwrap(), tampered_again);
    assert_eq!(fs::read_to_string(&saved_path).unwrap(), tampered_target);
}

#[test]
fn install_diff_covers_module_body_edits_asset_conflicts_and_manifest_refresh() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    seed_runtime_dirs(home, &[".codex"]);

    assert!(run_onefold(home, &["init", "--examples"]).status.success());
    assert!(run_onefold(home, &["install", "--apply"]).status.success());

    // 1. Body-only module edit (frontmatter unchanged) must show up in `install --diff`.
    let writing_src = home.join(".config/onefold/modules/writing.md");
    let mut writing = fs::read_to_string(&writing_src).unwrap();
    writing.push_str("\n- Extra body rule for diff coverage.\n");
    fs::write(&writing_src, &writing).unwrap();

    let diff_out = run_onefold(home, &["install", "--diff", "--json"]);
    assert!(
        diff_out.status.success(),
        "stdout: {}",
        stdout_str(&diff_out)
    );
    let diff_json: serde_json::Value = serde_json::from_slice(&diff_out.stdout).unwrap();
    assert_eq!(diff_json["has_changes"], true);
    assert_eq!(diff_json["has_conflicts"], false);
    let writing_asset = diff_json["assets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["key"] == "writing")
        .unwrap();
    assert_eq!(writing_asset["status"], "update");
    assert!(
        writing_asset["diff"]
            .as_str()
            .unwrap()
            .contains("+- Extra body rule for diff coverage.")
    );
    assert!(run_onefold(home, &["install", "--apply"]).status.success());

    // 2. Tampered installed asset must report `has_conflicts: true` and exit 1 in `install --diff`.
    let writing_installed = home.join(".local/share/onefold/modules/writing.md");
    fs::write(&writing_installed, "tampered on disk\n").unwrap();
    let asset_conflict_diff = run_onefold(home, &["install", "--diff", "--json"]);
    assert_eq!(asset_conflict_diff.status.code(), Some(1));
    let ac_json: serde_json::Value = serde_json::from_slice(&asset_conflict_diff.stdout).unwrap();
    assert_eq!(ac_json["ok"], false);
    assert_eq!(ac_json["has_conflicts"], true);
    assert!(
        ac_json["assets"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a["key"] == "writing" && a["status"] == "tampered_conflict")
    );
    // Adopt restores cleanly and saves an override backup of the tampered asset.
    let adopt_asset = run_onefold(home, &["install", "--adopt", "--apply", "--json"]);
    assert!(adopt_asset.status.success());
    let adopt_asset_json: serde_json::Value = serde_json::from_slice(&adopt_asset.stdout).unwrap();
    assert_eq!(
        adopt_asset_json["override_backups"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // 3. Manifest comment-only edit changes input_sha256: doctor drifts and install/diff agree has_changes=true.
    let manifest_path = home.join(".config/onefold/onefold.toml");
    let mut manifest = fs::read_to_string(&manifest_path).unwrap();
    manifest.push_str("# harmless comment\n");
    fs::write(&manifest_path, &manifest).unwrap();

    assert_eq!(run_onefold(home, &["doctor"]).status.code(), Some(1));
    let prev = run_onefold(home, &["install", "--json"]);
    let prev_json: serde_json::Value = serde_json::from_slice(&prev.stdout).unwrap();
    assert_eq!(prev_json["has_changes"], true);
    assert_eq!(prev_json["receipts_refresh_needed"], true);
    let mdiff = run_onefold(home, &["install", "--diff", "--json"]);
    let mdiff_json: serde_json::Value = serde_json::from_slice(&mdiff.stdout).unwrap();
    assert_eq!(mdiff_json["has_changes"], true);
    assert_eq!(mdiff_json["receipts_refresh_needed"], true);
    assert!(run_onefold(home, &["install", "--apply"]).status.success());
    assert!(run_onefold(home, &["doctor"]).status.success());

    // 4. Retired asset that was already deleted on disk drops its orphaned receipt cleanly.
    fs::remove_file(&writing_src).unwrap();
    fs::remove_file(&writing_installed).unwrap();
    assert_eq!(run_onefold(home, &["doctor"]).status.code(), Some(1));
    assert!(run_onefold(home, &["install", "--apply"]).status.success());
    assert!(run_onefold(home, &["doctor"]).status.success());
}

#[test]
fn runtime_typo_detection_host_toml_strictness_and_warnings_surface() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    seed_runtime_dirs(home, &[".codex", ".claude"]);
    assert!(run_onefold(home, &["init"]).status.success());

    // Module typo `[claud]` fails closed with a spelling suggestion instead of silently targeting 0 runtimes.
    let mod_path = home.join(".config/onefold/modules/bad.md");
    fs::write(
        &mod_path,
        "---\nwhen: Testing typo\nruntimes: [claud]\n---\n\n# Body\n",
    )
    .unwrap();
    let bad = run_onefold(home, &["install", "--json"]);
    assert_eq!(bad.status.code(), Some(1));
    let bad_json: serde_json::Value = serde_json::from_slice(&bad.stdout).unwrap();
    assert_eq!(bad_json["error"]["kind"], "config");
    assert!(
        bad_json["error"]["message"]
            .as_str()
            .unwrap()
            .contains("did you mean `claude`")
    );

    // Trailing non-comment garbage after `]` is rejected.
    fs::write(
        &mod_path,
        "---\nwhen: Testing trailing garbage\nruntimes: [codex] garbage\n---\n\n# Body\n",
    )
    .unwrap();
    assert_eq!(run_onefold(home, &["install"]).status.code(), Some(1));

    // All-unknown non-typo runtime list fails instead of silently dropping the module everywhere.
    fs::write(
        &mod_path,
        "---\nwhen: Testing unknown only\nruntimes: [future-only]\n---\n\n# Body\n",
    )
    .unwrap();
    let zero = run_onefold(home, &["install", "--json"]);
    assert_eq!(zero.status.code(), Some(1));
    assert!(stdout_str(&zero).contains("no recognized runtimes"));

    // Mixed known + future runtime succeeds and surfaces warnings in BOTH `install` and `why`.
    fs::write(
        &mod_path,
        "---\nwhen: Testing forward compat\nruntimes: [codex, future-runtime]\n---\n\n# Body\n",
    )
    .unwrap();
    let ok_install = run_onefold(home, &["install", "--json"]);
    assert!(ok_install.status.success());
    let ok_json: serde_json::Value = serde_json::from_slice(&ok_install.stdout).unwrap();
    assert!(
        ok_json["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap().contains("future-runtime"))
    );
    let ok_why = run_onefold(
        home,
        &["why", "--runtime", "codex", "--json", "forward compat"],
    );
    assert!(ok_why.status.success());
    let why_json: serde_json::Value = serde_json::from_slice(&ok_why.stdout).unwrap();
    assert!(
        why_json["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap().contains("future-runtime"))
    );

    // host.toml rejects ANY unknown runtime (even non-typo future names) because it is host-local.
    let host_toml = home.join(".local/share/onefold/host.toml");
    fs::create_dir_all(host_toml.parent().unwrap()).unwrap();
    fs::write(&host_toml, "skip_runtimes = [\"grock\"]\n").unwrap();
    let bad_host = run_onefold(home, &["install", "--json"]);
    assert_eq!(bad_host.status.code(), Some(1));
    assert!(stdout_str(&bad_host).contains("did you mean 'grok'"));
}

#[cfg(unix)]
#[test]
fn init_next_steps_bridge_receipts_and_unowned_bridge_retention() {
    use std::os::unix::fs::symlink;

    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    seed_runtime_dirs(home, &[".gemini/config"]);
    let ag_profile_cfg = home.join(".t3/userdata/providers/antigravity/prof1/config");
    fs::create_dir_all(&ag_profile_cfg).unwrap();

    // `onefold init` numbered steps include `onefold t3 link-antigravity --apply` when unlinked homes exist.
    let init_out = run_onefold(home, &["init"]);
    assert!(init_out.status.success());
    let init_txt = stdout_str(&init_out);
    assert!(
        init_txt.contains("5. Link T3 Antigravity homes:     onefold t3 link-antigravity --apply")
    );
    assert!(init_txt.contains("6. Verify live state:             onefold doctor"));

    // Standalone `t3 link-antigravity --apply` refuses to create a dangling symlink before install.
    let early_link = run_onefold(home, &["t3", "link-antigravity", "--apply", "--json"]);
    assert_eq!(early_link.status.code(), Some(1));
    assert!(stdout_str(&early_link).contains("does not exist yet"));
    assert!(!ag_profile_cfg.join("AGENTS.md").exists());

    // After install, `t3 link-antigravity --apply` creates the link and records a bridge receipt.
    assert!(run_onefold(home, &["install", "--apply"]).status.success());
    let linked = run_onefold(home, &["t3", "link-antigravity", "--apply"]);
    assert!(linked.status.success());
    let link_path = ag_profile_cfg.join("AGENTS.md");
    assert!(
        fs::symlink_metadata(&link_path)
            .unwrap()
            .file_type()
            .is_symlink()
    );

    // Uninstall removes the onefold-owned symlink AND the now-empty target file (no dangling symlink!).
    assert!(
        run_onefold(home, &["uninstall", "--apply"])
            .status
            .success()
    );
    assert!(fs::symlink_metadata(&link_path).is_err());
    assert!(!home.join(".gemini/config/AGENTS.md").exists());

    // Now simulate a pre-existing user-created (unowned) symlink: uninstall must NOT delete the symlink
    // and must retain an empty regular file so the user symlink never dangles.
    let shared_ag = home.join(".gemini/config/AGENTS.md");
    symlink(&shared_ag, &link_path).unwrap();
    assert!(run_onefold(home, &["install", "--apply"]).status.success());
    assert!(
        run_onefold(home, &["uninstall", "--apply"])
            .status
            .success()
    );
    assert!(
        fs::symlink_metadata(&link_path)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert!(shared_ag.is_file());
    assert_eq!(fs::read_to_string(&shared_ag).unwrap(), "");
}

#[cfg(unix)]
#[test]
fn unix_file_mode_crlf_preservation_and_doctor_shape_swap_check() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    seed_runtime_dirs(home, &[".claude", ".codex"]);

    let claude_path = home.join(".claude/CLAUDE.md");
    let original = "# Personal Rules\r\n\r\nKeep CRLF and 0644 mode.\r\n";
    fs::write(&claude_path, original).unwrap();
    fs::set_permissions(&claude_path, fs::Permissions::from_mode(0o644)).unwrap();

    assert!(run_onefold(home, &["init", "--examples"]).status.success());
    assert!(run_onefold(home, &["install", "--apply"]).status.success());

    let mode_after_install = fs::symlink_metadata(&claude_path)
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode_after_install, 0o644);
    assert!(
        fs::read_to_string(&claude_path)
            .unwrap()
            .starts_with(original)
    );

    // Uninstall restores exact CRLF bytes AND preserves 0644 permissions.
    assert!(
        run_onefold(home, &["uninstall", "--apply"])
            .status
            .success()
    );
    let mode_after_uninstall = fs::symlink_metadata(&claude_path)
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode_after_uninstall, 0o644);
    assert_eq!(fs::read_to_string(&claude_path).unwrap(), original);

    // Shape-swap doctor check: if a stray unreceipted file exists at the new shape path, doctor flags Conflict.
    assert!(run_onefold(home, &["install", "--apply"]).status.success());
    let writing_file = home.join(".config/onefold/modules/writing.md");
    let writing_body = fs::read_to_string(&writing_file).unwrap();
    fs::remove_file(&writing_file).unwrap();
    fs::create_dir_all(home.join(".config/onefold/modules/writing")).unwrap();
    fs::write(
        home.join(".config/onefold/modules/writing/module.md"),
        &writing_body,
    )
    .unwrap();
    let stray_installed = home.join(".local/share/onefold/modules/writing/module.md");
    fs::create_dir_all(stray_installed.parent().unwrap()).unwrap();
    fs::write(&stray_installed, &writing_body).unwrap();

    let doc = run_onefold(home, &["doctor", "--json"]);
    assert_eq!(doc.status.code(), Some(1));
    let doc_json: serde_json::Value = serde_json::from_slice(&doc.stdout).unwrap();
    let writing_row = doc_json["assets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|a| a["key"] == "writing")
        .unwrap();
    assert_eq!(writing_row["health"], "conflict");
}

#[cfg(unix)]
#[test]
fn bridge_lifecycle_prevalidates_receipts_cleans_on_retirement_and_preserves_modified_relative_links()
 {
    use std::os::unix::fs::symlink;

    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    seed_runtime_dirs(home, &[".codex", ".gemini/config"]);
    let ag_profile = home.join(".t3/userdata/providers/antigravity/prof-1/config");
    fs::create_dir_all(&ag_profile).unwrap();

    assert!(
        run_onefold(home, &["init", "--link-antigravity"])
            .status
            .success()
    );
    assert!(run_onefold(home, &["install", "--apply"]).status.success());

    let ag_shared = home.join(".gemini/config/AGENTS.md");
    let ag_link = ag_profile.join("AGENTS.md");
    assert!(ag_shared.is_file());
    assert!(
        fs::symlink_metadata(&ag_link)
            .unwrap()
            .file_type()
            .is_symlink()
    );

    // 1. Retiring Antigravity via host.toml cleans up owned bridge symlink AND removes shared file.
    let host_toml = home.join(".local/share/onefold/host.toml");
    fs::write(
        &host_toml,
        "schema = 1\nskip_runtimes = [\"antigravity\"]\n",
    )
    .unwrap();

    let diff_out = run_onefold(home, &["install", "--diff", "--json"]);
    assert!(
        diff_out.status.success(),
        "stderr: {}",
        stderr_str(&diff_out)
    );
    let diff_json: serde_json::Value = serde_json::from_slice(&diff_out.stdout).unwrap();
    assert!(
        diff_json["bridge_actions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b["outcome"] == "would_remove"),
        "expected would_remove bridge action in diff: {diff_json}"
    );

    let retire_apply = run_onefold(home, &["install", "--apply"]);
    assert!(
        retire_apply.status.success(),
        "stderr: {}",
        stderr_str(&retire_apply)
    );
    assert!(
        fs::symlink_metadata(&ag_link).is_err(),
        "owned Antigravity bridge symlink must be removed on retirement"
    );
    assert!(
        !ag_shared.exists(),
        "shared Antigravity AGENTS.md should be deleted once owned bridge is removed"
    );

    // 2. Re-enable Antigravity, then replace owned absolute symlink with an equivalent relative symlink.
    // Uninstall must NOT leave that relative symlink dangling (Daybreak Blue RB-1).
    fs::remove_file(&host_toml).unwrap();
    assert!(run_onefold(home, &["install", "--apply"]).status.success());
    assert!(fs::symlink_metadata(&ag_link).is_ok());

    fs::remove_file(&ag_link).unwrap();
    symlink("../../../../../../.gemini/config/AGENTS.md", &ag_link).unwrap();

    let uninstall_out = run_onefold(home, &["uninstall", "--apply"]);
    assert!(
        uninstall_out.status.success(),
        "stderr: {}",
        stderr_str(&uninstall_out)
    );
    assert!(
        fs::symlink_metadata(&ag_link)
            .unwrap()
            .file_type()
            .is_symlink(),
        "modified relative bridge symlink must be left in place"
    );
    assert!(
        ag_shared.is_file(),
        "shared Antigravity file must be retained empty so relative bridge does not dangle"
    );
    assert_eq!(fs::read_to_string(&ag_shared).unwrap(), "");

    // 3. Standalone `t3 link-antigravity --apply` validates receipt schema BEFORE creating any symlink,
    // even when the future receipt schema changes field types (schema-first check).
    fs::remove_file(&ag_link).unwrap();
    let receipts_path = home.join(".local/share/onefold/receipts.json");
    fs::write(
        &receipts_path,
        r#"{"schema": 99, "targets": ["future-array-shape"], "assets": {}}"#,
    )
    .unwrap();
    let bad_link = run_onefold(home, &["t3", "link-antigravity", "--apply", "--json"]);
    assert_eq!(bad_link.status.code(), Some(1));
    let bad_json: serde_json::Value = serde_json::from_slice(&bad_link.stdout).unwrap();
    assert_eq!(bad_json["error"]["kind"], "config");
    assert!(
        bad_json["error"]["message"]
            .as_str()
            .unwrap()
            .contains("schema 99"),
        "expected schema-first upgrade message, got: {bad_json}"
    );
    assert!(
        fs::symlink_metadata(&ag_link).is_err(),
        "no symlink may be created when receipt validation fails"
    );
}

#[cfg(unix)]
#[test]
fn init_refuses_symlinked_config_root_and_symlinked_import_source() {
    use std::os::unix::fs::symlink;

    // 1. Symlinked ~/.config/onefold must be refused without writing to the redirected directory.
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    let outside = TempDir::new().unwrap();
    fs::create_dir_all(home.join(".config")).unwrap();
    symlink(outside.path(), home.join(".config/onefold")).unwrap();

    let out = run_onefold(home, &["init", "--json"]);
    assert_eq!(out.status.code(), Some(1));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["error"]["kind"], "unsafe_path");
    assert!(
        !outside.path().join("onefold.toml").exists(),
        "init must not follow a symlinked config root"
    );

    // 2. Symlinked --import source must be refused.
    let tmp2 = TempDir::new().unwrap();
    let home2 = tmp2.path();
    let secret = outside.path().join("secret.md");
    fs::write(&secret, "top secret\n").unwrap();
    fs::create_dir_all(home2.join(".claude")).unwrap();
    symlink(&secret, home2.join(".claude/CLAUDE.md")).unwrap();

    let import_out = run_onefold(home2, &["init", "--import", "claude", "--json"]);
    assert_eq!(import_out.status.code(), Some(1));
    let import_json: serde_json::Value = serde_json::from_slice(&import_out.stdout).unwrap();
    assert_eq!(import_json["error"]["kind"], "unsafe_path");
    assert!(!home2.join(".config/onefold/core.md").exists());
}

#[test]
fn portable_path_validation_rejects_case_collisions_and_windows_reserved_names() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    seed_runtime_dirs(home, &[".codex"]);
    assert!(run_onefold(home, &["init"]).status.success());

    // Base defines `Visual.md`; overlay defines `visual.md` -> must fail closed across layers.
    fs::write(
        home.join(".config/onefold/modules/Visual.md"),
        "---\nwhen: UI design\n---\nBase body\n",
    )
    .unwrap();
    let overlay_dir = tmp.path().join("overlay");
    fs::create_dir_all(overlay_dir.join("modules")).unwrap();
    fs::write(
        overlay_dir.join("modules/visual.md"),
        "---\nwhen: UI design override\n---\nOverlay body\n",
    )
    .unwrap();

    let collide = run_onefold(
        home,
        &[
            "render",
            "--overlay",
            overlay_dir.to_str().unwrap(),
            "--json",
        ],
    );
    assert_eq!(collide.status.code(), Some(1));
    let collide_json: serde_json::Value = serde_json::from_slice(&collide.stdout).unwrap();
    assert_eq!(collide_json["error"]["kind"], "overlay");
    assert!(
        collide_json["error"]["message"]
            .as_str()
            .unwrap()
            .contains("case-colliding"),
        "expected case-collision message, got: {collide_json}"
    );

    // Windows reserved device name in references/ must be refused on all OSes.
    fs::remove_file(home.join(".config/onefold/modules/Visual.md")).unwrap();
    let refs_dir = home.join(".config/onefold/modules/notes/references");
    fs::create_dir_all(&refs_dir).unwrap();
    fs::write(
        home.join(".config/onefold/modules/notes/module.md"),
        "---\nwhen: Writing notes\n---\nBody\n",
    )
    .unwrap();
    fs::write(refs_dir.join("CON.md"), "reserved on Windows\n").unwrap();

    let reserved = run_onefold(home, &["render", "--json"]);
    assert_eq!(reserved.status.code(), Some(1));
    let reserved_json: serde_json::Value = serde_json::from_slice(&reserved.stdout).unwrap();
    assert_eq!(reserved_json["error"]["kind"], "config");
    assert!(
        reserved_json["error"]["message"]
            .as_str()
            .unwrap()
            .contains("reserved device name"),
        "expected Windows reserved name error, got: {reserved_json}"
    );
}

#[test]
fn cli_flag_conflicts_doctor_projections_env_warnings_and_why_skip_filtering() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    seed_runtime_dirs(home, &[".codex", ".gemini/config", ".cursor"]);
    assert!(run_onefold(home, &["init", "--examples"]).status.success());

    // 1. Clap enforces `--diff --apply` and `--unattended` without `--apply` as exit code 2 (usage).
    let bad_diff = run_onefold(home, &["install", "--diff", "--apply", "--json"]);
    assert_eq!(bad_diff.status.code(), Some(2));
    let bad_diff_json: serde_json::Value = serde_json::from_slice(&bad_diff.stdout).unwrap();
    assert_eq!(bad_diff_json["error"]["kind"], "usage");

    let bad_unattended = run_onefold(home, &["install", "--unattended", "--json"]);
    assert_eq!(bad_unattended.status.code(), Some(2));
    let bad_unatt_json: serde_json::Value = serde_json::from_slice(&bad_unattended.stdout).unwrap();
    assert_eq!(bad_unatt_json["error"]["kind"], "usage");

    // 2. Projected Antigravity cap: existing unmanaged file is under 24 KB, but adding onefold block
    // pushes projected total over 24 KB -> doctor must report `next_action: "review"`, NOT `"install"`.
    let ag_path = home.join(".gemini/config/AGENTS.md");
    fs::write(&ag_path, "x".repeat(23_500)).unwrap();
    let doc_cap = run_onefold(home, &["doctor", "--json"]);
    assert_eq!(doc_cap.status.code(), Some(1));
    let doc_cap_json: serde_json::Value = serde_json::from_slice(&doc_cap.stdout).unwrap();
    assert_eq!(doc_cap_json["next_action"], "review");
    let ag_row = doc_cap_json["targets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["runtime"] == "antigravity")
        .unwrap();
    assert!(
        ag_row["findings"].as_array().unwrap().iter().any(|f| f
            .as_str()
            .unwrap_or("")
            .contains("projected Antigravity file")),
        "expected projected cap finding: {ag_row}"
    );
    fs::remove_file(&ag_path).unwrap();

    // 3. Install cleanly, then verify CODEX_HOME warning and corrupt T3 settings.json failure.
    assert!(run_onefold(home, &["install", "--apply"]).status.success());

    let custom_codex = tmp.path().join("custom-codex-home");
    fs::create_dir_all(&custom_codex).unwrap();
    let doc_env = onefold_cmd()
        .env("CODEX_HOME", &custom_codex)
        .arg("--home")
        .arg(home)
        .args(["doctor", "--json"])
        .output()
        .unwrap();
    assert!(doc_env.status.success(), "stderr: {}", stderr_str(&doc_env));
    let doc_env_json: serde_json::Value = serde_json::from_slice(&doc_env.stdout).unwrap();
    assert!(
        doc_env_json["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("CODEX_HOME")),
        "expected CODEX_HOME warning: {doc_env_json}"
    );

    // Corrupt T3 settings.json must make doctor fail with `next_action: "review"`.
    let t3_dir = home.join(".t3/userdata");
    fs::create_dir_all(&t3_dir).unwrap();
    fs::write(t3_dir.join("settings.json"), "{ not valid json").unwrap();
    let doc_t3 = run_onefold(home, &["doctor", "--json"]);
    assert_eq!(doc_t3.status.code(), Some(1));
    let doc_t3_json: serde_json::Value = serde_json::from_slice(&doc_t3.stdout).unwrap();
    assert_eq!(doc_t3_json["ok"], false);
    assert_eq!(doc_t3_json["next_action"], "review");
    fs::remove_file(t3_dir.join("settings.json")).unwrap();

    // 4. `onefold why` omits runtimes skipped via host.toml unless explicitly requested with `--runtime`.
    fs::write(
        home.join(".local/share/onefold/host.toml"),
        "schema = 1\nskip_runtimes = [\"cursor\"]\n",
    )
    .unwrap();
    let why_default = run_onefold(home, &["why", "UI layout", "--json"]);
    assert!(why_default.status.success());
    let why_json: serde_json::Value = serde_json::from_slice(&why_default.stdout).unwrap();
    assert!(
        !why_json["runtimes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["runtime"] == "cursor"),
        "skipped runtime cursor should be omitted from default `why` output: {why_json}"
    );
    let why_explicit = run_onefold(home, &["why", "--runtime", "cursor", "UI layout", "--json"]);
    assert!(why_explicit.status.success());
    let why_explicit_json: serde_json::Value =
        serde_json::from_slice(&why_explicit.stdout).unwrap();
    assert_eq!(why_explicit_json["runtimes"].as_array().unwrap().len(), 1);
    assert_eq!(why_explicit_json["runtimes"][0]["runtime"], "cursor");
}

#[test]
fn cursor_target_mdc_frontmatter_lifecycle_and_t3_gating() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();

    // Seed T3 settings.json with active `cursor` ("Grok Build") AND stale legacy `grok` ACP entry,
    // without creating `~/.cursor` or `~/.grok` on disk.
    let t3_dir = home.join(".t3/userdata");
    fs::create_dir_all(&t3_dir).unwrap();
    fs::write(
        t3_dir.join("settings.json"),
        r#"{
  "providerInstances": {
    "cursor": { "driver": "cursor", "enabled": true },
    "grok": { "driver": "grok", "enabled": true }
  }
}"#,
    )
    .unwrap();

    assert!(run_onefold(home, &["init"]).status.success());
    // Default manifest includes `cursor` and omits opt-in `grok`.
    let manifest_raw = fs::read_to_string(home.join(".config/onefold/onefold.toml")).unwrap();
    assert!(manifest_raw.contains("\"cursor\""), "{manifest_raw}");
    assert!(!manifest_raw.contains("\"grok\""), "{manifest_raw}");

    // Even if a manifest explicitly lists `"grok"`, stale T3 `driver: "grok"` must NOT
    // trigger presence gating when `~/.grok` is absent, whereas `driver: "cursor"` DOES.
    fs::write(
        home.join(".config/onefold/onefold.toml"),
        "schema = 1\nruntimes = [\"cursor\", \"grok\"]\n",
    )
    .unwrap();

    let diff_out = run_onefold(home, &["install", "--diff", "--json"]);
    assert!(
        diff_out.status.success(),
        "stderr: {}",
        stderr_str(&diff_out)
    );
    let diff_json: serde_json::Value = serde_json::from_slice(&diff_out.stdout).unwrap();
    let diff_targets = diff_json["targets"].as_array().unwrap();
    assert_eq!(diff_targets.len(), 1, "{diff_json}");
    assert_eq!(diff_targets[0]["runtime"], "cursor");
    assert_eq!(diff_targets[0]["status"], "create");
    assert!(
        diff_targets[0]["diff"]
            .as_str()
            .unwrap()
            .contains("alwaysApply: true"),
        "expected alwaysApply frontmatter in create diff: {diff_json}"
    );
    assert!(
        diff_json["skipped_runtimes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["runtime"] == "grok"),
        "legacy T3 grok entry must not activate grok without ~/.grok: {diff_json}"
    );

    // Apply creates `~/.cursor/rules/onefold.mdc` cleanly with 0 unmanaged bytes & 0 preserved lines.
    let apply_out = run_onefold(home, &["install", "--apply", "--json"]);
    assert!(
        apply_out.status.success(),
        "stderr: {}",
        stderr_str(&apply_out)
    );
    let apply_json: serde_json::Value = serde_json::from_slice(&apply_out.stdout).unwrap();
    assert_eq!(apply_json["targets"][0]["runtime"], "cursor");
    assert_eq!(apply_json["targets"][0]["preserved_user_lines"], 0);
    assert_eq!(apply_json["targets"][0]["unmanaged_bytes"], 0);
    assert!(!home.join(".grok").exists());

    let cursor_file = home.join(".cursor/rules/onefold.mdc");
    let content = fs::read_to_string(&cursor_file).unwrap();
    assert!(content.starts_with("---\n"));
    assert!(content.contains("alwaysApply: true\n---"));
    assert!(content.contains("<!-- onefold:begin -->"));

    let doc_ok = run_onefold(home, &["doctor", "--json"]);
    assert!(doc_ok.status.success(), "stdout: {}", stdout_str(&doc_ok));
    let doc_ok_json: serde_json::Value = serde_json::from_slice(&doc_ok.stdout).unwrap();
    assert_eq!(doc_ok_json["ok"], true);
    assert!(
        doc_ok_json["warnings"].as_array().unwrap().is_empty(),
        "no warnings expected without ~/.grok: {doc_ok_json}"
    );

    // Updating source core.md updates `onefold.mdc` in place with 0 false preserved user lines.
    fs::write(
        home.join(".config/onefold/core.md"),
        "# Core\nUpdated rule for Cursor.\n",
    )
    .unwrap();
    let update_out = run_onefold(home, &["install", "--apply", "--json"]);
    assert!(update_out.status.success());
    let update_json: serde_json::Value = serde_json::from_slice(&update_out.stdout).unwrap();
    assert_eq!(update_json["targets"][0]["action"], "update");
    assert_eq!(update_json["targets"][0]["preserved_user_lines"], 0);

    // Editing `alwaysApply: true` -> `alwaysApply: false` triggers doctor conflict and fails install closed.
    let broken = fs::read_to_string(&cursor_file)
        .unwrap()
        .replace("alwaysApply: true", "alwaysApply: false");
    fs::write(&cursor_file, &broken).unwrap();

    let doc_bad = run_onefold(home, &["doctor", "--json"]);
    assert_eq!(doc_bad.status.code(), Some(1));
    let doc_bad_json: serde_json::Value = serde_json::from_slice(&doc_bad.stdout).unwrap();
    assert_eq!(doc_bad_json["ok"], false);
    assert_eq!(doc_bad_json["next_action"], "review");
    assert_eq!(doc_bad_json["targets"][0]["health"], "conflict");
    assert!(
        doc_bad_json["targets"][0]["findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f.as_str().unwrap_or("").contains("alwaysApply: true")),
        "expected alwaysApply finding: {doc_bad_json}"
    );

    let install_bad = run_onefold(home, &["install", "--apply", "--json"]);
    assert_eq!(install_bad.status.code(), Some(1));
    let install_bad_json: serde_json::Value = serde_json::from_slice(&install_bad.stdout).unwrap();
    assert_eq!(install_bad_json["error"]["kind"], "ownership_conflict");

    // Restore valid frontmatter -> clean uninstall deletes `onefold.mdc` (no empty stub left behind).
    fs::write(
        &cursor_file,
        broken.replace("alwaysApply: false", "alwaysApply: true"),
    )
    .unwrap();
    let uninst = run_onefold(home, &["uninstall", "--apply", "--json"]);
    assert!(uninst.status.success(), "stderr: {}", stderr_str(&uninst));
    assert!(
        !cursor_file.exists(),
        "clean uninstall should remove onefold.mdc"
    );

    // Reinstall, append custom user prose below managed block -> uninstall preserves frontmatter + prose.
    assert!(run_onefold(home, &["install", "--apply"]).status.success());
    let with_notes = format!(
        "{}\n# Custom Cursor rule\nKeep diffs small.\n",
        fs::read_to_string(&cursor_file).unwrap()
    );
    fs::write(&cursor_file, with_notes).unwrap();
    assert!(
        run_onefold(home, &["uninstall", "--apply"])
            .status
            .success()
    );
    let remaining = fs::read_to_string(&cursor_file).unwrap();
    assert!(remaining.contains("alwaysApply: true"));
    assert!(remaining.contains("# Custom Cursor rule\nKeep diffs small."));
    assert!(!remaining.contains("<!-- onefold:begin -->"));

    // `--import cursor` strips YAML frontmatter when importing into core.md.
    let imp = run_onefold(home, &["init", "--import", "cursor", "--force", "--json"]);
    assert!(imp.status.success(), "stderr: {}", stderr_str(&imp));
    let imported_core = fs::read_to_string(home.join(".config/onefold/core.md")).unwrap();
    assert!(!imported_core.contains("alwaysApply:"));
    assert!(imported_core.contains("# Custom Cursor rule\nKeep diffs small."));
}

#[test]
fn doctor_detects_grok_compat_double_and_triple_loading_and_clears_when_mitigated() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    seed_runtime_dirs(home, &[".claude", ".cursor", ".grok"]);
    assert!(run_onefold(home, &["init"]).status.success());
    assert!(run_onefold(home, &["install", "--apply"]).status.success());

    // 1. Default init has claude + cursor (no grok in manifest), but `~/.grok` exists:
    //    standalone grok loads BOTH `~/.claude/CLAUDE.md` and `~/.cursor/rules/onefold.mdc` -> 2x warning.
    let doc_2x = run_onefold(home, &["doctor", "--json"]);
    assert!(doc_2x.status.success(), "stdout: {}", stdout_str(&doc_2x));
    let doc_2x_json: serde_json::Value = serde_json::from_slice(&doc_2x.stdout).unwrap();
    assert_eq!(doc_2x_json["ok"], true);
    assert!(
        doc_2x_json["warnings"].as_array().unwrap().iter().any(|w| {
            let s = w.as_str().unwrap_or("");
            s.contains("load onefold 2x")
                && s.contains("compat.claude.agents")
                && s.contains("compat.cursor.rules")
        }),
        "expected 2x claude+cursor grok warning: {doc_2x_json}"
    );

    // 2. Opting into `"grok"` in onefold.toml creates `~/.grok/AGENTS.md` -> 3x warning.
    fs::write(
        home.join(".config/onefold/onefold.toml"),
        "schema = 1\nruntimes = [\"claude\", \"cursor\", \"grok\"]\n",
    )
    .unwrap();
    assert!(run_onefold(home, &["install", "--apply"]).status.success());

    let doc_3x = run_onefold(home, &["doctor", "--json"]);
    assert!(doc_3x.status.success());
    let doc_3x_json: serde_json::Value = serde_json::from_slice(&doc_3x.stdout).unwrap();
    assert!(
        doc_3x_json["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("load onefold 3x")),
        "expected 3x grok warning: {doc_3x_json}"
    );

    // 3. Disabling only `[compat.claude] agents = false` in `~/.grok/config.toml` drops 3x -> 2x (grok + cursor).
    let grok_cfg = home.join(".grok/config.toml");
    fs::write(&grok_cfg, "[compat.claude]\nagents = false\n").unwrap();
    let doc_gc = run_onefold(home, &["doctor", "--json"]);
    assert!(doc_gc.status.success());
    let doc_gc_json: serde_json::Value = serde_json::from_slice(&doc_gc.stdout).unwrap();
    assert!(
        doc_gc_json["warnings"].as_array().unwrap().iter().any(|w| {
            let s = w.as_str().unwrap_or("");
            s.contains("load onefold 2x") && s.contains("compat.cursor.rules")
        }),
        "expected 2x grok+cursor warning: {doc_gc_json}"
    );

    // 4. Disabling both compat cells in `~/.grok/config.toml` clears the warning completely.
    fs::write(
        &grok_cfg,
        "[compat.claude]\nagents = false\n\n[compat.cursor]\nrules = false\n",
    )
    .unwrap();
    let doc_clean = run_onefold(home, &["doctor", "--json"]);
    assert!(doc_clean.status.success());
    let doc_clean_json: serde_json::Value = serde_json::from_slice(&doc_clean.stdout).unwrap();
    assert!(
        doc_clean_json["warnings"].as_array().unwrap().is_empty(),
        "expected zero warnings after disabling both compat cells: {doc_clean_json}"
    );

    // 5. Env var overrides (`GROK_CLAUDE_AGENTS_ENABLED`, `GROK_CURSOR_RULES_ENABLED`) also clear it.
    fs::remove_file(&grok_cfg).unwrap();
    let doc_env = onefold_cmd()
        .env("GROK_CLAUDE_AGENTS_ENABLED", "false")
        .env("GROK_CURSOR_RULES_ENABLED", "0")
        .arg("--home")
        .arg(home)
        .args(["doctor", "--json"])
        .output()
        .unwrap();
    assert!(doc_env.status.success());
    let doc_env_json: serde_json::Value = serde_json::from_slice(&doc_env.stdout).unwrap();
    assert!(
        doc_env_json["warnings"].as_array().unwrap().is_empty(),
        "expected env overrides to silence grok overlap warning: {doc_env_json}"
    );

    // 6. GROK_HOME env override warning fires when `grok` is active.
    let custom_grok = tmp.path().join("custom-grok-home");
    fs::create_dir_all(&custom_grok).unwrap();
    let doc_grok_home = onefold_cmd()
        .env("GROK_HOME", &custom_grok)
        .env("GROK_CLAUDE_AGENTS_ENABLED", "false")
        .env("GROK_CURSOR_RULES_ENABLED", "false")
        .arg("--home")
        .arg(home)
        .args(["doctor", "--json"])
        .output()
        .unwrap();
    assert!(doc_grok_home.status.success());
    let doc_grok_home_json: serde_json::Value =
        serde_json::from_slice(&doc_grok_home.stdout).unwrap();
    assert!(
        doc_grok_home_json["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("GROK_HOME")),
        "expected GROK_HOME warning: {doc_grok_home_json}"
    );
}

#[test]
fn grok_zero_copy_module_mismatch_unreadable_config_and_mdc_exclusions_are_warned() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    seed_runtime_dirs(home, &[".claude", ".cursor", ".grok"]);
    assert!(run_onefold(home, &["init"]).status.success());

    // Add a grok-only module and a cursor-only module to test compat-only scope drift.
    fs::write(
        home.join(".config/onefold/modules/grok-only.md"),
        "---\nwhen: Running standalone grok tasks\nruntimes: [grok]\n---\nGrok body.\n",
    )
    .unwrap();
    fs::write(
        home.join(".config/onefold/modules/cursor-only.md"),
        "---\nwhen: Running Cursor tasks\nruntimes: [cursor]\n---\nCursor body.\n",
    )
    .unwrap();
    assert!(run_onefold(home, &["install", "--apply"]).status.success());

    // 1. Disable BOTH compat cells with no native `~/.grok/AGENTS.md` -> 0x warning!
    let grok_cfg = home.join(".grok/config.toml");
    fs::write(
        &grok_cfg,
        "[compat.claude]\nagents = false\n\n[compat.cursor]\nrules = false\n",
    )
    .unwrap();
    let doc_0x = run_onefold(home, &["doctor", "--json"]);
    assert!(doc_0x.status.success());
    let doc_0x_json: serde_json::Value = serde_json::from_slice(&doc_0x.stdout).unwrap();
    assert!(
        doc_0x_json["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("load 0x onefold")),
        "expected 0x grok warning: {doc_0x_json}"
    );

    // 2. Re-enable cursor compat only -> 1x via cursor, warns about grok-only omitted & cursor-only leaked!
    fs::write(&grok_cfg, "[compat.claude]\nagents = false\n").unwrap();
    let doc_scope = run_onefold(home, &["doctor", "--json"]);
    assert!(doc_scope.status.success());
    let doc_scope_json: serde_json::Value = serde_json::from_slice(&doc_scope.stdout).unwrap();
    assert!(
        doc_scope_json["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| {
                let s = w.as_str().unwrap_or("");
                s.contains("grok-only") && s.contains("cursor-only")
            }),
        "expected compat scope mismatch warning: {doc_scope_json}"
    );

    // 3. `why --runtime grok` works even when grok is not in onefold.toml.
    let why_grok = run_onefold(
        home,
        &["why", "--runtime", "grok", "standalone grok", "--json"],
    );
    assert!(
        why_grok.status.success(),
        "stderr: {}",
        stderr_str(&why_grok)
    );
    let why_grok_json: serde_json::Value = serde_json::from_slice(&why_grok.stdout).unwrap();
    assert_eq!(why_grok_json["runtimes"][0]["runtime"], "grok");
    assert_eq!(why_grok_json["runtimes"][0]["active_on_host"], false);

    // 4. Corrupt ~/.grok/config.toml surfaces a parse warning instead of failing silently.
    fs::write(&grok_cfg, "[[invalid toml").unwrap();
    let doc_bad_cfg = run_onefold(home, &["doctor", "--json"]);
    assert!(doc_bad_cfg.status.success());
    let doc_bad_cfg_json: serde_json::Value = serde_json::from_slice(&doc_bad_cfg.stdout).unwrap();
    assert!(
        doc_bad_cfg_json["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("could not parse")),
        "expected grok config parse warning: {doc_bad_cfg_json}"
    );

    // 5. Cursor `.mdc` with quoted `"true"` fails strict frontmatter validation in doctor & install.
    let cursor_file = home.join(".cursor/rules/onefold.mdc");
    let quoted = fs::read_to_string(&cursor_file)
        .unwrap()
        .replace("alwaysApply: true", "alwaysApply: \"true\"");
    fs::write(&cursor_file, &quoted).unwrap();
    let doc_quoted = run_onefold(home, &["doctor", "--json"]);
    assert_eq!(doc_quoted.status.code(), Some(1));
    let doc_quoted_json: serde_json::Value = serde_json::from_slice(&doc_quoted.stdout).unwrap();
    assert_eq!(doc_quoted_json["ok"], false);
    assert_eq!(doc_quoted_json["next_action"], "review");
}

#[test]
fn opencode_512kib_cap_env_overrides_instructions_overlap_and_fallback_are_enforced() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    seed_runtime_dirs(home, &[".claude", ".config/opencode"]);
    assert!(run_onefold(home, &["init"]).status.success());

    // 1. OpenCode > 512 KiB fails closed on install and triggers review in doctor.
    let oc_path = home.join(".config/opencode/AGENTS.md");
    fs::write(&oc_path, "a".repeat(524_289)).unwrap();
    let inst_over = run_onefold(home, &["install", "--apply", "--json"]);
    assert_eq!(inst_over.status.code(), Some(1));
    let inst_over_json: serde_json::Value = serde_json::from_slice(&inst_over.stdout).unwrap();
    assert_eq!(inst_over_json["error"]["kind"], "opencode_cap_exceeded");

    let doc_over = run_onefold(home, &["doctor", "--json"]);
    assert_eq!(doc_over.status.code(), Some(1));
    let doc_over_json: serde_json::Value = serde_json::from_slice(&doc_over.stdout).unwrap();
    assert_eq!(doc_over_json["next_action"], "review");
    fs::remove_file(&oc_path).unwrap();

    // 2. Clean install, then opencode.json `instructions` pointing at ~/.claude/CLAUDE.md warns.
    assert!(run_onefold(home, &["install", "--apply"]).status.success());
    fs::write(
        home.join(".config/opencode/opencode.json"),
        r#"{ "instructions": ["~/.claude/CLAUDE.md"] }"#,
    )
    .unwrap();
    let doc_dup = run_onefold(home, &["doctor", "--json"]);
    assert!(doc_dup.status.success());
    let doc_dup_json: serde_json::Value = serde_json::from_slice(&doc_dup.stdout).unwrap();
    assert!(
        doc_dup_json["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w
                .as_str()
                .unwrap_or("")
                .contains("load onefold 2x in OpenCode")),
        "expected OpenCode instructions overlap warning: {doc_dup_json}"
    );
    fs::remove_file(home.join(".config/opencode/opencode.json")).unwrap();

    // 3. XDG_CONFIG_HOME and OPENCODE_CONFIG_DIR overrides trigger warnings in doctor & install preview.
    let alt_xdg = tmp.path().join("alt-xdg");
    fs::create_dir_all(&alt_xdg).unwrap();
    let inst_xdg = onefold_cmd()
        .env("XDG_CONFIG_HOME", &alt_xdg)
        .arg("--home")
        .arg(home)
        .args(["install", "--json"])
        .output()
        .unwrap();
    assert!(inst_xdg.status.success());
    let inst_xdg_json: serde_json::Value = serde_json::from_slice(&inst_xdg.stdout).unwrap();
    assert!(
        inst_xdg_json["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("XDG_CONFIG_HOME")),
        "expected XDG_CONFIG_HOME warning in install preview: {inst_xdg_json}"
    );

    // 4. Skipping opencode while ~/.claude/CLAUDE.md has onefold triggers fallback warning.
    fs::write(
        home.join(".local/share/onefold/host.toml"),
        "schema = 1\nskip_runtimes = [\"opencode\"]\n",
    )
    .unwrap();
    assert!(run_onefold(home, &["install", "--apply"]).status.success());
    let doc_fb = run_onefold(home, &["doctor", "--json"]);
    assert!(doc_fb.status.success());
    let doc_fb_json: serde_json::Value = serde_json::from_slice(&doc_fb.stdout).unwrap();
    assert!(
        doc_fb_json["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("fall back to")),
        "expected OpenCode Claude fallback warning: {doc_fb_json}"
    );
}

#[test]
fn extra_homes_pi_kiro_t3_shadows_antigravity_siblings_and_t3_precedence_work() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();
    seed_runtime_dirs(
        home,
        &[".codex", ".claude", ".gemini/config", ".pi/agent", ".kiro"],
    );
    assert!(run_onefold(home, &["init"]).status.success());

    // Opt into `pi` and `kiro` in onefold.toml, plus configure `[[extra_homes]]` in host.toml.
    fs::write(
        home.join(".config/onefold/onefold.toml"),
        "schema = 1\nruntimes = [\"codex\", \"claude\", \"antigravity\", \"pi\", \"kiro\"]\n",
    )
    .unwrap();
    let work_claude = home.join(".claude-work");
    fs::create_dir_all(&work_claude).unwrap();
    fs::create_dir_all(home.join(".local/share/onefold")).unwrap();
    fs::write(
        home.join(".local/share/onefold/host.toml"),
        format!(
            "schema = 1\n\n[[extra_homes]]\nruntime = \"claude\"\npath = \"{}\"\n",
            work_claude.to_string_lossy().replace('\\', "\\\\")
        ),
    )
    .unwrap();

    let inst = run_onefold(home, &["install", "--apply", "--json"]);
    assert!(inst.status.success(), "stderr: {}", stderr_str(&inst));
    assert!(home.join(".pi/agent/AGENTS.md").is_file());
    assert!(home.join(".kiro/steering/onefold.md").is_file());
    assert!(work_claude.join("CLAUDE.md").is_file());

    // Custom T3 homePath matching an `extra_homes` entry should NOT emit a custom_home_warning;
    // an unsupported enabled T3 driver SHOULD emit an informational warning.
    let t3_state = home.join(".t3/userdata");
    fs::create_dir_all(&t3_state).unwrap();
    fs::write(
        t3_state.join("settings.json"),
        serde_json::json!({
            "providerInstances": {
                "claude-work": {
                    "driver": "claudeAgent",
                    "enabled": true,
                    "config": { "homePath": work_claude.to_string_lossy() }
                },
                "muse": { "driver": "muse", "enabled": true }
            }
        })
        .to_string(),
    )
    .unwrap();

    // Missing Codex shadow AGENTS.md symlink now triggers doctor failure (`next_action: review`).
    let codex_shadow = t3_state.join("providers/codex/acct1/shadow");
    fs::create_dir_all(&codex_shadow).unwrap();
    let doc_shadow = run_onefold(home, &["doctor", "--json"]);
    assert_eq!(doc_shadow.status.code(), Some(1));
    let doc_shadow_json: serde_json::Value = serde_json::from_slice(&doc_shadow.stdout).unwrap();
    assert_eq!(doc_shadow_json["next_action"], "review");
    assert!(
        doc_shadow_json["custom_home_warnings"]
            .as_array()
            .unwrap()
            .is_empty(),
        "extra_homes should satisfy custom_home_warnings: {doc_shadow_json}"
    );
    assert!(
        doc_shadow_json["t3_findings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f
                .as_str()
                .unwrap_or("")
                .contains("missing AGENTS.md symlink")),
        "expected missing Codex shadow finding: {doc_shadow_json}"
    );
    assert!(
        doc_shadow_json["warnings"]
            .as_array()
            .unwrap()
            .iter()
            .any(|w| w
                .as_str()
                .unwrap_or("")
                .contains("unsupported driver 'muse'")),
        "expected unsupported driver warning: {doc_shadow_json}"
    );
    fs::remove_dir_all(t3_state.join("providers")).unwrap();

    // Antigravity sibling duplicate + Claude rules duplicate warnings.
    fs::write(
        home.join(".gemini/GEMINI.md"),
        "<!-- onefold:begin -->\ndup\n<!-- onefold:end -->\n",
    )
    .unwrap();
    fs::create_dir_all(home.join(".claude/rules")).unwrap();
    fs::write(
        home.join(".claude/rules/dup.md"),
        "<!-- onefold:begin -->\ndup\n<!-- onefold:end -->\n",
    )
    .unwrap();
    let doc_sibs = run_onefold(home, &["doctor", "--json"]);
    assert!(doc_sibs.status.success());
    let doc_sibs_json: serde_json::Value = serde_json::from_slice(&doc_sibs.stdout).unwrap();
    let warns = doc_sibs_json["warnings"].as_array().unwrap();
    assert!(
        warns.iter().any(|w| w
            .as_str()
            .unwrap_or("")
            .contains("Antigravity sibling file")),
        "expected Antigravity sibling warning: {doc_sibs_json}"
    );
    assert!(
        warns
            .iter()
            .any(|w| w.as_str().unwrap_or("").contains("Claude rules file")),
        "expected Claude rules duplicate warning: {doc_sibs_json}"
    );

    // Contradictory `[t3] discover = false` with `link_antigravity = true` fails closed.
    fs::write(
        home.join(".config/onefold/onefold.toml"),
        "schema = 1\nruntimes = [\"codex\"]\n\n[t3]\ndiscover = false\nlink_antigravity = true\n",
    )
    .unwrap();
    let bad_t3 = run_onefold(home, &["doctor", "--json"]);
    assert_eq!(bad_t3.status.code(), Some(2));
    assert!(stdout_str(&bad_t3).contains("contradictory [t3]"));

    // Explicit `--t3-state-dir` overrides `[t3] state_dir` in manifest, and whitespace-only
    // Codex `AGENTS.override.md` is ignored while non-empty override fails `why` AND `doctor`.
    fs::write(
        home.join(".config/onefold/onefold.toml"),
        "schema = 1\nruntimes = [\"codex\"]\n\n[t3]\ndiscover = true\nstate_dir = \"~/wrong-t3\"\n",
    )
    .unwrap();
    fs::remove_file(home.join(".local/share/onefold/host.toml")).unwrap();
    assert!(run_onefold(home, &["install", "--apply"]).status.success());
    fs::write(home.join(".codex/AGENTS.override.md"), "   \n\t\n").unwrap();
    let doc_ws = onefold_cmd()
        .arg("--home")
        .arg(home)
        .arg("--t3-state-dir")
        .arg(&t3_state)
        .args(["doctor", "--json"])
        .output()
        .unwrap();
    assert!(doc_ws.status.success(), "stdout: {}", stdout_str(&doc_ws));

    fs::write(home.join(".codex/AGENTS.override.md"), "# Real override\n").unwrap();
    let why_ov = run_onefold(home, &["why", "--runtime", "codex", "fix bug", "--json"]);
    assert!(why_ov.status.success());
    let why_ov_json: serde_json::Value = serde_json::from_slice(&why_ov.stdout).unwrap();
    assert_eq!(
        why_ov_json["ok"], false,
        "why must report ok:false when codex override shadows AGENTS.md: {why_ov_json}"
    );
}
