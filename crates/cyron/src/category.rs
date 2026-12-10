//! The four plain groups the redesign sorts removable space into.
//!
//! The backend tags each cache with ai, ide, packages, containers or windows.
//! People see AI tools, Coding projects, Browsers and Windows. This module has
//! no GPUI dependency so the mapping can be unit-tested on any host.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    AiTools,
    CodingProjects,
    Browsers,
    Windows,
}

/// Editors whose caches are mostly AI features, grouped with AI tools.
const AI_EDITORS: [&str; 2] = ["Cursor", "Antigravity"];
const BROWSERS: [&str; 3] = ["Google Chrome", "Microsoft Edge", "Mozilla Firefox"];

impl Category {
    pub const ALL: [Category; 4] = [
        Category::AiTools,
        Category::CodingProjects,
        Category::Browsers,
        Category::Windows,
    ];

    /// Groups a cache by the backend category and the tool that owns it.
    pub fn for_cache(category: &str, tool: &str) -> Self {
        let tool = tool.trim();
        match category.trim().to_ascii_lowercase().as_str() {
            "ai" => Self::AiTools,
            "ide" if AI_EDITORS.iter().any(|t| t.eq_ignore_ascii_case(tool)) => Self::AiTools,
            "ide" | "packages" | "containers" => Self::CodingProjects,
            _ if BROWSERS.iter().any(|t| t.eq_ignore_ascii_case(tool)) => Self::Browsers,
            _ => Self::Windows,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::AiTools => "AI tools",
            Self::CodingProjects => "Coding projects",
            Self::Browsers => "Browsers",
            Self::Windows => "Windows",
        }
    }

    /// One line under the group name, in plain words.
    pub fn explanation(self) -> &'static str {
        match self {
            Self::AiTools => "Copies AI apps keep to load faster. They rebuild by themselves.",
            Self::CodingProjects => "Downloaded packages and build output your projects can recreate.",
            Self::Browsers => "Saved copies of web pages. Browsers fetch them again when needed.",
            Self::Windows => "Temporary files, update leftovers and crash reports.",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ai_tools_include_ai_editors() {
        assert_eq!(Category::for_cache("ai", "Ollama"), Category::AiTools);
        assert_eq!(Category::for_cache("ide", "Cursor"), Category::AiTools);
        assert_eq!(Category::for_cache("ide", "Antigravity"), Category::AiTools);
    }

    #[test]
    fn developer_caches_are_coding_projects() {
        assert_eq!(Category::for_cache("ide", "VS Code"), Category::CodingProjects);
        assert_eq!(Category::for_cache("packages", "npm"), Category::CodingProjects);
        assert_eq!(Category::for_cache("containers", "Docker Desktop"), Category::CodingProjects);
    }

    #[test]
    fn browsers_split_out_of_windows() {
        assert_eq!(Category::for_cache("windows", "Google Chrome"), Category::Browsers);
        assert_eq!(Category::for_cache("windows", "Microsoft Edge"), Category::Browsers);
        assert_eq!(Category::for_cache("windows", "Windows Update"), Category::Windows);
        assert_eq!(Category::for_cache("something-new", "Thing"), Category::Windows);
    }
}
