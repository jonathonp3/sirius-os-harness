#[cfg(test)]
mod tests {
    use crate::snapshot::{capture, restore_last};

    #[tokio::test]
    async fn restores_a_tracked_file_to_the_checkpoint() {
        let root = tempfile::tempdir().unwrap();
        let data = tempfile::tempdir().unwrap();
        let workspace = root.path();
        for args in [
            vec!["init", "-q"],
            vec!["config", "user.email", "test@example.invalid"],
            vec!["config", "user.name", "Test"],
        ] {
            assert!(tokio::process::Command::new("git")
                .arg("-C")
                .arg(workspace)
                .args(&args)
                .status()
                .await
                .unwrap()
                .success());
        }
        std::fs::write(workspace.join("a.txt"), "before\n").unwrap();
        assert!(tokio::process::Command::new("git")
            .arg("-C")
            .arg(workspace)
            .args(["add", "a.txt"])
            .status()
            .await
            .unwrap()
            .success());
        assert!(tokio::process::Command::new("git")
            .arg("-C")
            .arg(workspace)
            .args(["commit", "-qm", "base"])
            .status()
            .await
            .unwrap()
            .success());
        assert!(capture(workspace, data.path(), "session").await.unwrap());
        std::fs::write(workspace.join("a.txt"), "after\n").unwrap();
        let message = restore_last(workspace, data.path(), "session")
            .await
            .unwrap();
        assert!(message.contains("restored"));
        assert_eq!(
            std::fs::read_to_string(workspace.join("a.txt")).unwrap(),
            "before\n"
        );
    }
}
