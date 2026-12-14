#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LangSpec {
    pub slug: &'static str,
    pub ext: &'static str,
    pub comment: &'static str,
}

pub const LANGS: &[LangSpec] = &[
    LangSpec { slug: "cpp", ext: ".cpp", comment: "//" },
    LangSpec { slug: "java", ext: ".java", comment: "//" },
    LangSpec { slug: "python", ext: ".py", comment: "#" },
    LangSpec { slug: "python3", ext: ".py3", comment: "#" },
    LangSpec { slug: "c", ext: ".c", comment: "//" },
    LangSpec { slug: "csharp", ext: ".cs", comment: "//" },
    LangSpec { slug: "javascript", ext: ".js", comment: "//" },
    LangSpec { slug: "ruby", ext: ".rb", comment: "#" },
    LangSpec { slug: "swift", ext: ".swift", comment: "//" },
    LangSpec { slug: "golang", ext: ".go", comment: "//" },
    LangSpec { slug: "scala", ext: ".scala", comment: "//" },
    LangSpec { slug: "kotlin", ext: ".kt", comment: "//" },
    LangSpec { slug: "rust", ext: ".rs", comment: "//" },
    LangSpec { slug: "php", ext: ".php", comment: "//" },
    LangSpec { slug: "typescript", ext: ".ts", comment: "//" },
    LangSpec { slug: "racket", ext: ".rkt", comment: ";" },
    LangSpec { slug: "erlang", ext: ".erl", comment: "%" },
    LangSpec { slug: "elixir", ext: ".ex", comment: "#" },
    LangSpec { slug: "dart", ext: ".dart", comment: "//" },
    LangSpec { slug: "mysql", ext: ".sql", comment: "--" },
    LangSpec { slug: "mssql", ext: ".sql", comment: "--" },
    LangSpec { slug: "oraclesql", ext: ".sql", comment: "--" },
    LangSpec { slug: "postgresql", ext: ".sql", comment: "--" },
    LangSpec { slug: "pythondata", ext: ".py", comment: "#" },
    LangSpec { slug: "bash", ext: ".sh", comment: "#" },
    LangSpec { slug: "cangjie", ext: ".cj", comment: "//" },
];

pub const LEETCODE_BASE: &str = "https://leetcode.com";
pub const LEETCODE_DETAIL_BASE: &str = "https://leetcode.com/submissions/detail/";
pub const LEETCODE_SLUG_BASE: &str = "https://leetcode.com/problems/";
