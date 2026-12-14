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
fn init_examples_install_preserves_user_content_and_uninstall_restores_exact_file() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();

    let claude_path = home.join(".claude").join("CLAUDE.md");
    fs::create_dir_all(claude_path.parent().unwrap()).unwrap();
    let original_claude = "# Existing personal Claude rules\n\nKeep commits small.\n";
    fs::write(&claude_path, original_claude).unwrap();

    // 1. Init with --examples discovers existing files without modifying them.
    let init_out = run_kith(home, &["init", "--examples"]);
    assert!(
        init_out.status.success(),
        "stderr: {}",
        stderr_str(&init_out)
    );
    assert!(stdout_str(&init_out).contains("Existing runtime instruction files discovered"));
    assert!(home.join(".config/kith/core.md").is_file());
    assert!(home.join(".config/kith/modules/engineering.md").is_file());
    assert!(home.join(".config/kith/modules/visual/module.md").is_file());
    assert!(
        home.join(".config/kith/modules/visual/references/examples.md")
            .is_file()
    );
    assert_eq!(fs::read_to_string(&claude_path).unwrap(), original_claude);

    // 2. Render --explain shows per-runtime context budget including existing unmanaged bytes.
    let explain = run_kith(home, &["render", "--explain"]);
    assert!(explain.status.success(), "stderr: {}", stderr_str(&explain));
    let explain_txt = stdout_str(&explain);
    assert!(explain_txt.contains("per-runtime context budget:"));
    assert!(explain_txt.contains("Antigravity cap:"));
    assert!(explain_txt.contains("unmanaged="));

    // 3. Preview install makes zero writes and reports preserved user lines.
    let preview = run_kith(home, &["install"]);
    assert!(preview.status.success(), "stderr: {}", stderr_str(&preview));
    let preview_txt = stdout_str(&preview);
    assert!(preview_txt.contains("preview — pass --apply to write"));
    assert!(preview_txt.contains("preserved 3 existing user lines (0 modified/deleted)"));
    assert_eq!(fs::read_to_string(&claude_path).unwrap(), original_claude);

    // 4. Apply install writes blocks with `inline:` axioms, preserves user text, installs modules & references.
    let applied = run_kith(home, &["install", "--apply"]);
    assert!(applied.status.success(), "stderr: {}", stderr_str(&applied));
    let updated_claude = fs::read_to_string(&claude_path).unwrap();
    assert!(updated_claude.starts_with(original_claude.trim_end()));
    assert!(updated_claude.contains("<!-- kith:begin -->"));
    assert!(updated_claude.contains("Prefer dense tables for repeated comparison"));
    assert!(
        home.join(".local/share/kith/modules/engineering.md")
            .is_file()
    );
    assert!(
        home.join(".local/share/kith/modules/visual/module.md")
            .is_file()
    );
    assert!(
        home.join(".local/share/kith/modules/visual/references/examples.md")
            .is_file()
    );
    assert!(home.join(".local/share/kith/backups").is_dir());

    // 5. Doctor passes cleanly.
    let doc = run_kith(home, &["doctor"]);
    assert!(
        doc.status.success(),
        "stdout: {}\nstderr: {}",
        stdout_str(&doc),
        stderr_str(&doc)
    );
    assert!(stdout_str(&doc).contains("kith doctor: OK"));

    // 6. Uninstall strips only kith blocks & assets and restores original Claude file byte-identically.
    let un = run_kith(home, &["uninstall", "--apply"]);
    assert!(un.status.success(), "stderr: {}", stderr_str(&un));
    assert_eq!(fs::read_to_string(&claude_path).unwrap(), original_claude);
    assert!(
        !home
            .join(".local/share/kith/modules/engineering.md")
            .exists()
    );
    assert!(
        !home
            .join(".local/share/kith/modules/visual/references/examples.md")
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

    let out = run_kith(home, &["init", "--import", "codex"]);
    assert!(out.status.success(), "stderr: {}", stderr_str(&out));
    assert!(stdout_str(&out).contains("Imported existing codex instructions"));

    let core = fs::read_to_string(home.join(".config/kith/core.md")).unwrap();
    assert_eq!(core, custom_rules);
    assert_eq!(fs::read_to_string(&codex_path).unwrap(), custom_rules);
}

#[test]
fn doctor_distinguishes_outdated_source_from_external_tampering_and_install_fails_closed() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();

    assert!(run_kith(home, &["init"]).status.success());
    assert!(run_kith(home, &["install", "--apply"]).status.success());
    assert!(run_kith(home, &["doctor"]).status.success());

    // Editing user text OUTSIDE the managed block stays OK.
    let claude_path = home.join(".claude/CLAUDE.md");
    let claude_content = fs::read_to_string(&claude_path).unwrap();
    fs::write(
        &claude_path,
        format!("# Added personal note\n\n{claude_content}"),
    )
    .unwrap();
    assert!(run_kith(home, &["doctor"]).status.success());

    // Editing source `core.md` makes doctor report `outdated` (not `tampered`).
    let core_path = home.join(".config/kith/core.md");
    fs::write(&core_path, "# Core\n\nUpdated core principle.\n").unwrap();
    let doc_outdated = run_kith(home, &["doctor", "--json"]);
    assert!(!doc_outdated.status.success());
    let json: serde_json::Value = serde_json::from_slice(&doc_outdated.stdout).unwrap();
    assert_eq!(json["ok"], false);
    assert_eq!(json["targets"][0]["health"], "outdated");

    // Normal `install --apply` updates outdated files cleanly.
    assert!(run_kith(home, &["install", "--apply"]).status.success());
    assert!(run_kith(home, &["doctor"]).status.success());

    // Externally editing INSIDE the managed block triggers `tampered` and blocks install.
    let codex_path = home.join(".codex/AGENTS.md");
    let tampered = fs::read_to_string(&codex_path)
        .unwrap()
        .replace("Updated core principle.", "ROGUE EDIT");
    fs::write(&codex_path, tampered).unwrap();

    let doc_tampered = run_kith(home, &["doctor", "--json"]);
    assert!(!doc_tampered.status.success());
    let json: serde_json::Value = serde_json::from_slice(&doc_tampered.stdout).unwrap();
    assert_eq!(json["targets"][0]["health"], "tampered");

    let blocked = run_kith(home, &["install", "--apply"]);
    assert!(!blocked.status.success());
    assert!(stderr_str(&blocked).contains("edited externally"));

    let adopted = run_kith(home, &["install", "--adopt", "--apply"]);
    assert!(adopted.status.success(), "stderr: {}", stderr_str(&adopted));
    assert!(run_kith(home, &["doctor"]).status.success());
}

#[test]
fn overlays_enforce_whole_module_replacement_and_trust_boundary() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();

    assert!(run_kith(home, &["init", "--examples"]).status.success());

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
    let dup = run_kith(
        home,
        &["render", "--overlay", overlay_dir.to_str().unwrap()],
    );
    assert!(!dup.status.success());
    assert!(stderr_str(&dup).contains("duplicate module 'visual'"));

    // Configure overlay with `allow_override = true` in kith.toml.
    let manifest_path = home.join(".config/kith/kith.toml");
    let mut manifest = fs::read_to_string(&manifest_path).unwrap();
    manifest.push_str(&format!(
        "\n[[overlays]]\npath = \"{}\"\nallow_override = true\n",
        overlay_dir.display().to_string().replace('\\', "\\\\")
    ));
    fs::write(&manifest_path, &manifest).unwrap();

    // Install: whole-module replacement installs ONLY `private-example.md`, NOT base `examples.md`.
    let applied = run_kith(home, &["install", "--apply"]);
    assert!(applied.status.success(), "stderr: {}", stderr_str(&applied));
    assert!(
        home.join(".local/share/kith/modules/visual/references/private-example.md")
            .is_file()
    );
    assert!(
        !home
            .join(".local/share/kith/modules/visual/references/examples.md")
            .exists()
    );
    assert!(run_kith(home, &["doctor"]).status.success());

    // Overlay carrying a nested `kith.toml` must fail closed (trust boundary).
    fs::write(overlay_dir.join("kith.toml"), "schema = 1\n").unwrap();
    let nested = run_kith(home, &["render"]);
    assert!(!nested.status.success());
    assert!(stderr_str(&nested).contains("content-only"));
}

#[test]
fn binary_references_hash_cleanly_and_detect_tampering() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();

    assert!(run_kith(home, &["init", "--examples"]).status.success());

    // Drop a synthetic binary PNG-like blob (with NUL and invalid UTF-8 bytes) into `references/`.
    let png_bytes: Vec<u8> = vec![
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0xFF, 0xFE,
    ];
    fs::write(
        home.join(".config/kith/modules/visual/references/layout.png"),
        &png_bytes,
    )
    .unwrap();

    let applied = run_kith(home, &["install", "--apply"]);
    assert!(applied.status.success(), "stderr: {}", stderr_str(&applied));
    let installed_png = home.join(".local/share/kith/modules/visual/references/layout.png");
    assert_eq!(fs::read(&installed_png).unwrap(), png_bytes);
    assert!(run_kith(home, &["doctor"]).status.success());

    // Tampering with the binary reference is detected by doctor.
    fs::write(&installed_png, b"corrupted").unwrap();
    let doc = run_kith(home, &["doctor", "--json"]);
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
fn runtime_scoping_and_kith_why_report_matches_exclusions_and_shadowing() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();

    assert!(run_kith(home, &["init", "--examples"]).status.success());

    // Add a Codex-only module via frontmatter `runtimes: [codex]`.
    fs::write(
        home.join(".config/kith/modules/personal.md"),
        "---\nwhen: Personal calendar, email, or assistant tasks\ninline: Keep personal notes isolated from coding contexts.\nruntimes: [codex]\n---\n\n# Personal assistant\n",
    )
    .unwrap();

    assert!(run_kith(home, &["install", "--apply"]).status.success());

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

    // `kith why --runtime claude` matches `visual` and explicitly notes `personal` was excluded.
    let why = run_kith(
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
    let why_codex = run_kith(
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

    assert!(run_kith(home, &["init"]).status.success());
    let huge = format!("# Huge core\n\n{}\n", "a".repeat(25_000));
    fs::write(home.join(".config/kith/core.md"), huge).unwrap();

    let out = run_kith(home, &["install", "--apply"]);
    assert!(!out.status.success());
    assert!(stderr_str(&out).contains("Antigravity rule cap exceeded"));
}

#[test]
fn t3_contracts_and_receipt_downgrade_refusal_work() {
    let tmp = TempDir::new().unwrap();
    let home = tmp.path();

    assert!(run_kith(home, &["init"]).status.success());
    assert!(run_kith(home, &["install", "--apply"]).status.success());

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
    let doc = run_kith(home, &["doctor"]);
    assert!(doc.status.success());
    assert!(stdout_str(&doc).contains("claude-work"));
    assert!(!custom_claude.exists());

    // T3 Antigravity unlinked home triggers doctor failure, resolved by `link-antigravity --apply`.
    let ag_profile_cfg = t3_state.join("providers/antigravity/deadbeef1234/config");
    fs::create_dir_all(&ag_profile_cfg).unwrap();
    let doc = run_kith(home, &["doctor"]);
    assert!(!doc.status.success());
    assert!(stdout_str(&doc).contains("does not link shared AGENTS.md"));

    #[cfg(unix)]
    {
        let link_out = run_kith(home, &["t3", "link-antigravity", "--apply"]);
        assert!(
            link_out.status.success(),
            "stderr: {}",
            stderr_str(&link_out)
        );
        assert!(run_kith(home, &["doctor"]).status.success());
    }

    // T3 Codex shadow regular-file conflict is detected read-only.
    let codex_shadow = t3_state.join("providers/codex/acct2/shadow");
    fs::create_dir_all(&codex_shadow).unwrap();
    fs::write(codex_shadow.join("AGENTS.md"), "rogue regular file").unwrap();
    let doc = run_kith(home, &["doctor"]);
    assert!(!doc.status.success());
    assert!(stdout_str(&doc).contains("conflicts with T3 shadow symlink contract"));

    // Receipt downgrade refusal.
    let receipts_path = home.join(".local/share/kith/receipts.json");
    fs::write(&receipts_path, r#"{"schema": 99}"#).unwrap();
    let out = run_kith(home, &["install"]);
    assert!(!out.status.success());
    assert!(stderr_str(&out).contains("newer than this kith binary"));
}
