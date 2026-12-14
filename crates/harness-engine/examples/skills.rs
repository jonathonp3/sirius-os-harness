//! Inspect how skills are discovered, filtered, and loaded.
//!
//! Run with no arguments for the current profile, or set HARNESS_APP_PROFILE
//! to see what a given app shows:
//!
//! ```text
//! cargo run -q -p harness-engine --example skills
//! HARNESS_APP_PROFILE=altair cargo run -q -p harness-engine --example skills
//! ```
//!
//! Exists so the claims in docs/skills-implementation.md can be checked
//! without launching an app.

fn main() -> anyhow::Result<()> {
    let home = std::env::var("HOME")?;
    let workspace = std::path::PathBuf::from(&home);

    println!("profile:  {:?}", harness_engine::capabilities::active());
    println!(
        "root:     {}",
        harness_engine::config_root().join("skills").display()
    );
    println!();

    // What the system prompt will list: discovered, visible, not disabled.
    let skills = harness_engine::agent::load_skills(&workspace);
    println!("visible to this profile ({}):", skills.len());
    for (name, description) in &skills {
        let short: String = description.chars().take(70).collect();
        let ellipsis = if description.chars().count() > 70 {
            "…"
        } else {
            ""
        };
        println!("  {name}");
        println!("      {short}{ellipsis}");
    }
    println!();

    // The `skill` tool resolves <root>/<name>/SKILL.md, so check that the same
    // names the prompt advertises are actually readable.
    let root = harness_engine::config_root().join("skills");
    println!("loadable by the skill tool:");
    for (name, _) in &skills {
        let path = root.join(name).join("SKILL.md");
        match std::fs::read_to_string(&path) {
            Ok(text) => println!("  ok        {name} ({} bytes)", text.len()),
            Err(_) => println!("  MISSING   {name} — advertised but not on disk"),
        }
    }
    Ok(())
}
