//! Plain words for every place Free up space can show.
//!
//! The backend names each location the way a developer would ("Renderer
//! cache", "Crate archives"). People see a short title and one sentence that
//! says what the files are and what happens if they go. The backend's own
//! note stays available under Show details.
//!
//! This module has no GPUI or cyron-core dependency, so its checks run on any
//! machine with `rustc --test`. One test reads the backend catalog straight
//! from `cyron-core/src/caches.rs`, so a new catalog entry without words here
//! fails the build's tests instead of showing a raw id.

/// A location's plain title and sentence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlainCopy {
    pub title: &'static str,
    pub sentence: &'static str,
}

const fn copy(title: &'static str, sentence: &'static str) -> Option<PlainCopy> {
    Some(PlainCopy { title, sentence })
}

/// The plain words for a catalog id, or `None` for an id this build doesn't
/// know. Callers fall back to the backend's own label then.
pub fn for_cache(id: &str) -> Option<PlainCopy> {
    match id {
        // ------------------------------------------------------------ AI tools
        "claude-code-projects" => copy(
            "Claude Code chats",
            "Your Claude Code conversations. Cyron never removes them.",
        ),
        "claude-code-shell-snapshots" => copy(
            "Claude Code terminal snapshots",
            "Claude Code saves your terminal setup here. It saves a new one each time it starts.",
        ),
        "claude-code-debug" => copy(
            "Claude Code problem reports",
            "Notes Claude Code writes when something goes wrong. It writes new ones if it needs them.",
        ),
        "claude-code-todos" => copy(
            "Claude Code to-do lists",
            "Checklists from unfinished Claude Code sessions. Your chats stay, but those lists go.",
        ),
        "claude-code-cache" => copy(
            "Claude Code working files",
            "Files Claude Code keeps to start faster. It makes them again when needed.",
        ),
        "codex-sessions" => copy(
            "Codex chats",
            "Your Codex conversations, used to pick up where you left off. Cyron never removes them.",
        ),
        "codex-log" => copy(
            "Codex activity notes",
            "Notes Codex writes while it runs. It starts new ones next time.",
        ),
        "gemini-tmp" => copy(
            "Gemini CLI chats and checkpoints",
            "Gemini CLI keeps your chats and saved checkpoints here. Cyron never removes them.",
        ),
        "gemini-history" => copy(
            "Gemini CLI chats",
            "Your Gemini CLI conversations. Cyron never removes them.",
        ),
        "ollama-models" => copy(
            "Ollama models",
            "AI models you downloaded. Getting them back means a very large download, so Cyron keeps them.",
        ),
        "ollama-logs" => copy(
            "Ollama activity notes",
            "Notes Ollama writes while it runs. It starts new ones next time.",
        ),
        "lmstudio-models" => copy(
            "LM Studio models (older folder)",
            "AI models you downloaded with an older LM Studio. Cyron keeps them.",
        ),
        "lmstudio-models-local" => copy(
            "LM Studio models",
            "AI models you downloaded. Getting them back means a very large download, so Cyron keeps them.",
        ),
        "lmstudio-conversations" => copy(
            "LM Studio chats",
            "Your LM Studio conversations. Cyron never removes them.",
        ),
        "lmstudio-config-presets" => copy(
            "LM Studio settings",
            "Your LM Studio presets and settings. Cyron never removes them.",
        ),
        "huggingface-home" => copy(
            "Hugging Face downloads and sign-in",
            "Models, datasets and your Hugging Face sign-in. Cyron keeps them.",
        ),
        "freebuff-config" => copy(
            "Freebuff settings",
            "Your Freebuff settings and skills. Cyron never removes them.",
        ),
        "lmstudio-logs" => copy(
            "LM Studio activity notes",
            "Notes LM Studio writes while it runs. It starts new ones next time.",
        ),
        "cursor-cache" => copy(
            "Cursor saved pages",
            "Cursor keeps a copy of web pages it has shown. Removing them may sign you out of Cursor.",
        ),
        "cursor-code-cache" => copy(
            "Cursor startup files",
            "Files that help Cursor open faster. It makes them again the next time you open it.",
        ),
        "cursor-gpu" => copy(
            "Cursor graphics files",
            "Drawing data Cursor saves for your graphics card. It makes it again when it opens.",
        ),
        "cursor-logs" => copy(
            "Cursor activity notes",
            "Notes Cursor writes while it runs. Your settings and chats aren't here.",
        ),
        "cursor-workspace-storage" => copy(
            "Cursor projects and chats",
            "Cursor keeps each project's state and your AI chats here. Cyron never removes them.",
        ),
        "cursor-history" => copy(
            "Cursor file history",
            "Earlier versions of files you edited, which may be the only copy of a change. Cyron keeps them.",
        ),
        "antigravity-cache" => copy(
            "Antigravity saved pages",
            "Antigravity keeps a copy of web pages it has shown. It makes them again the next time you open it.",
        ),
        "antigravity-code-cache" => copy(
            "Antigravity startup files",
            "Files that help Antigravity open faster. It makes them again the next time you open it.",
        ),
        "antigravity-gpu" => copy(
            "Antigravity graphics files",
            "Drawing data Antigravity saves for your graphics card. It makes it again when it opens.",
        ),
        "antigravity-logs" => copy(
            "Antigravity activity notes",
            "Notes Antigravity writes while it runs. Your settings and chats aren't here.",
        ),
        "antigravity-user" => copy(
            "Antigravity settings and history",
            "Your Antigravity settings, prompts and agent history. Cyron never removes them.",
        ),
        "antigravity-gemini" => copy(
            "Antigravity chats",
            "Your Antigravity conversations and what its agent remembers. Cyron never removes them.",
        ),
        "antigravity-cli" => copy(
            "Antigravity command-line settings",
            "Settings and chats for Antigravity's command-line tool. Cyron never removes them.",
        ),
        "antigravity-ide" => copy(
            "Antigravity agent state",
            "What Antigravity's agent remembers about your work. Cyron never removes it.",
        ),
        // ------------------------------------------------------- coding tools
        "vscode-cache" => copy(
            "VS Code saved pages",
            "VS Code keeps a copy of web pages it has shown. It makes them again the next time you open it.",
        ),
        "vscode-code-cache" => copy(
            "VS Code startup files",
            "Files that help VS Code open faster. It makes them again the next time you open it.",
        ),
        "vscode-gpu" => copy(
            "VS Code graphics files",
            "Drawing data VS Code saves for your graphics card. It makes it again when it opens.",
        ),
        "vscode-logs" => copy(
            "VS Code activity notes",
            "Notes VS Code writes while it runs. Your settings and extensions aren't here.",
        ),
        "vscode-workspace-storage" => copy(
            "VS Code extension data",
            "What your extensions save for each project, including chats. Cyron never removes it.",
        ),
        "vscode-history" => copy(
            "VS Code file history",
            "Earlier versions of files you edited, which may be the only copy of a change. Cyron keeps them.",
        ),
        "npm-cache" => copy(
            "npm downloads",
            "Packages npm downloaded before. It downloads them again when a project needs them.",
        ),
        "npm-cache-roaming" => copy(
            "npm downloads (second folder)",
            "More packages npm downloaded before. It downloads them again when a project needs them.",
        ),
        "pnpm-store" => copy(
            "pnpm package store",
            "Your projects link to packages kept here. Removing them means pnpm downloads everything again.",
        ),
        "pnpm-cache" => copy(
            "pnpm package lists",
            "Lists of package versions pnpm looked up. It looks them up again when needed.",
        ),
        "yarn-berry-cache" => copy(
            "Yarn package store",
            "Packages newer Yarn versions downloaded. Projects download them again on the next install.",
        ),
        "uv-cache" => copy(
            "uv downloads",
            "Python packages uv downloaded or built. It gets them again when a project needs them.",
        ),
        "poetry-cache" => copy(
            "Poetry downloads",
            "Python packages Poetry downloaded. It downloads them again when a project needs them.",
        ),
        "gradle-caches" => copy(
            "Gradle downloads",
            "Libraries your Java and Android builds share. Builds download them again and may fail offline until then.",
        ),
        "yarn-cache" => copy(
            "Yarn downloads",
            "Packages Yarn downloaded. Projects download them again on the next install.",
        ),
        "pip-cache" => copy(
            "pip downloads",
            "Python packages pip downloaded before. It downloads them again when needed.",
        ),
        "cargo-registry-cache" => copy(
            "Rust package downloads",
            "Rust packages Cargo downloaded. Builds without internet won't work until it downloads them again.",
        ),
        "cargo-git-db" => copy(
            "Rust packages from Git",
            "Rust packages Cargo copied from Git. It copies them again the next time a build needs them.",
        ),
        "nuget-packages" => copy(
            ".NET packages",
            "Packages your .NET projects use. Each project downloads them again on its next build.",
        ),
        "docker-wsl" => copy(
            "Docker images and data",
            "Your Docker images, containers and their data. Removing them destroys that data, so Cyron keeps it.",
        ),
        "docker-logs" => copy(
            "Docker activity notes",
            "Notes Docker Desktop writes while it runs. It starts new ones next time.",
        ),
        "wsl-distros" => copy(
            "Linux on Windows (WSL)",
            "Your Linux installs and every file in them. Cyron never removes them.",
        ),
        // ------------------------------------------------- Windows and browsers
        "user-temp" => copy(
            "Your temporary files",
            "Files apps made for a moment and didn't clean up. Files still in use are left alone.",
        ),
        "windows-temp" => copy(
            "Windows temporary files",
            "Temporary files for the whole PC. Some belong to programs that are running, so check first.",
        ),
        "crash-dumps" => copy(
            "Crash snapshots",
            "Saved when an app crashed. Nothing needs them unless you're reporting that crash.",
        ),
        "wer-report-archive" => copy(
            "Old problem reports",
            "Reports Windows kept about past crashes. Removing them clears that history on this PC.",
        ),
        "wer-report-queue" => copy(
            "Problem reports waiting to send",
            "Crash reports Windows hasn't sent yet. They may help explain a recent crash, so check first.",
        ),
        "inet-cache" => copy(
            "Windows saved web pages",
            "Copies of web pages Windows apps have shown. They load fresh the next time.",
        ),
        "chrome-cache" => copy(
            "Chrome saved pages",
            "Copies of websites Chrome has shown. Sites load fresh the next time you visit.",
        ),
        "edge-cache" => copy(
            "Edge saved pages",
            "Copies of websites Edge has shown. Sites load fresh the next time you visit.",
        ),
        "firefox-profiles" => copy(
            "Firefox profiles",
            "Your Firefox history, sign-ins and saved passwords. Cyron only measures them.",
        ),
        "windows-update-downloads" => copy(
            "Windows Update downloads",
            "Updates Windows downloaded. Windows manages these itself, so Cyron only measures them.",
        ),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ids in the backend catalog, read from its source so this test needs
    /// neither Windows nor cyron-core to run.
    fn catalog_ids() -> Vec<String> {
        let source = include_str!("../../cyron-core/src/caches.rs");
        let start = source
            .find("pub const CATALOG")
            .expect("caches.rs defines CATALOG");
        let body = &source[start..];
        let end = body.find("\n];").expect("CATALOG ends with ];");
        body[..end]
            .lines()
            .filter_map(|line| line.trim().strip_prefix("id: \""))
            .filter_map(|rest| rest.split('"').next())
            .map(str::to_string)
            .collect()
    }

    #[test]
    fn catalog_is_read() {
        let ids = catalog_ids();
        assert!(ids.len() >= 60, "only {} ids found", ids.len());
        assert!(ids.iter().any(|id| id == "cursor-cache"));
    }

    #[test]
    fn every_catalog_id_has_plain_words() {
        let missing: Vec<String> = catalog_ids()
            .into_iter()
            .filter(|id| for_cache(id).is_none())
            .collect();
        assert!(missing.is_empty(), "no plain words for {missing:?}");
    }

    #[test]
    fn copy_uses_plain_words() {
        for id in catalog_ids() {
            let words = for_cache(&id).unwrap();
            let text = format!("{} {}", words.title, words.sentence).to_lowercase();
            for jargon in [
                "cache",
                "quarantine",
                "regenerable",
                "registry",
                "artifact",
                "electron",
                "renderer",
                "sqlite",
            ] {
                assert!(!text.contains(jargon), "{id}: {jargon} in {text}");
            }
            assert!(
                words.sentence.ends_with('.'),
                "{id}: sentence ends without a full stop"
            );
            assert!(words.title.len() <= 40, "{id}: title too long for a row");
        }
    }

    #[test]
    fn unknown_ids_have_no_words() {
        assert_eq!(for_cache("not-a-real-id"), None);
    }
}
