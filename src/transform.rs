use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use minijinja::context;
use regex::Regex;
use serde::Serialize;

use crate::utils::{render_template, Logger};

pub const DEFAULT_DOC_TEMPLATE: &str = include_str!("../template/doc.md");

#[derive(Debug, Clone, Serialize)]
struct CodeSection {
    #[serde(rename = "type")]
    lang_type: String,
    solution: String,
}

pub fn transform(
    source: &Path,
    output: &Path,
    template_path: Option<&Path>,
    verbose: bool,
) -> Result<()> {
    let logger = Logger::new("Transform", if verbose { 3 } else { 0 });
    let source = resolve_path(source)?;
    let output = resolve_path(output)?;
    logger.log(&format!("Source: {}", source.display()));
    logger.log(&format!("Output: {}", output.display()));

    if !source.exists() {
        bail!("[Transform] {} does not exist", source.display());
    }
    if output.exists() {
        bail!("[Transform] {} already exists", output.display());
    }

    let template = match template_path {
        Some(tpl_path) => {
            if !tpl_path.exists() {
                bail!("[Transform] {} does not exist", tpl_path.display());
            }
            fs::read_to_string(tpl_path)
                .with_context(|| format!("Failed to read template {}", tpl_path.display()))?
        }
        None => DEFAULT_DOC_TEMPLATE.to_string(),
    };

    fs::create_dir_all(&output)
        .with_context(|| format!("Failed to create {}", output.display()))?;

    let root_readme = fs::read_to_string(source.join("README.md"))
        .with_context(|| format!("Failed to read {}/README.md", source.display()))?;
    fs::write(output.join("README.md"), fix_root_readme(&root_readme))
        .with_context(|| format!("Failed to write {}/README.md", output.display()))?;
    logger.log("Root level README.md created");

    let mut problems: Vec<String> = fs::read_dir(&source)
        .with_context(|| format!("Failed to read directory {}", source.display()))?
        .filter_map(|entry| entry.ok())
        .filter(|entry| {
            entry.file_type().map(|ft| ft.is_dir()).unwrap_or(false)
                && !entry.file_name().to_string_lossy().starts_with('.')
        })
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();

    problems.sort_by(|a, b| {
        parse_leading_int(a)
            .cmp(&parse_leading_int(b))
            .then_with(|| a.cmp(b))
    });
    logger.log(&format!("{} problems found", problems.len()));

    for problem in problems {
        let slug = slugify_problem_dir(&problem);
        let slug_dir = output.join(&slug);
        fs::create_dir_all(&slug_dir)
            .with_context(|| format!("Failed to create {}", slug_dir.display()))?;
        let doc = gen_doc(&source.join(&problem), &template)?;
        fs::write(slug_dir.join("index.md"), doc)
            .with_context(|| format!("Failed to write {}/index.md", slug_dir.display()))?;
        logger.log(&format!("{problem} transformed"));
    }

    logger.log("Transform Complete");
    Ok(())
}

pub fn gen_doc(src: &Path, template: &str) -> Result<String> {
    let title = src
        .file_name()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();

    let problem_raw = fs::read_to_string(src.join("README.md"))
        .with_context(|| format!("Failed to read {}/README.md", src.display()))?;
    let note = fs::read_to_string(src.join("NOTE.md")).unwrap_or_default();

    let mut source_files: Vec<PathBuf> = fs::read_dir(src)
        .with_context(|| format!("Failed to read {}", src.display()))?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|path| {
            path.is_file()
                && path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| !n.ends_with(".md") && !n.starts_with('.'))
                    .unwrap_or(false)
        })
        .collect();
    source_files.sort();

    let solutions: Vec<CodeSection> = source_files
        .into_iter()
        .map(|path| {
            let solution = fs::read_to_string(&path)
                .with_context(|| format!("Failed to read {}", path.display()))?;
            let lang_type = path
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or("")
                .to_string();
            Ok(CodeSection {
                lang_type,
                solution,
            })
        })
        .collect::<Result<Vec<_>>>()?;

    let heading_re = Regex::new(r"#[^\n]+\n").expect("valid heading regex");
    let problem = heading_re.replace(&problem_raw, "<br>\n\n").into_owned();

    render_template(
        template,
        context! {
            title => title,
            note => note,
            problem => problem,
            code => solutions,
        },
    )
}

pub fn slugify_problem_dir(problem: &str) -> String {
    let num_dot_re = Regex::new(r"(\d+)\.").expect("valid regex");
    let ws_re = Regex::new(r"\s+").expect("valid regex");

    let step1 = num_dot_re.replace(problem, "$1");
    let step2 = ws_re.replace_all(&step1, "-");
    step2.replace('\'', "").to_lowercase()
}

pub fn fix_root_readme(source: &str) -> String {
    let link_re = Regex::new(r"\(\./\d+\.[^)]+\)").expect("valid link regex");
    let num_dot_re = Regex::new(r"(\d+)\.").expect("valid num dot regex");
    let encoded_space_re = Regex::new(r"(%20)+").expect("valid %20 regex");
    let file_anchor_re =
        Regex::new(r"(\(\./[^)/]+/)[^/)]+\.([\w]+\))").expect("valid anchor regex");

    let stage1 = link_re.replace_all(source, |caps: &regex::Captures<'_>| {
        let matched = &caps[0];
        let no_dot = num_dot_re.replace(matched, "$1");
        let dashed = encoded_space_re.replace_all(&no_dot, "-");
        dashed.replace('\'', "").to_lowercase()
    });

    file_anchor_re
        .replace_all(&stage1, "${1}#${2}")
        .into_owned()
}

fn parse_leading_int(s: &str) -> i64 {
    let digits: String = s
        .trim_start()
        .chars()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse::<i64>().unwrap_or(i64::MAX)
}

fn resolve_path(p: &Path) -> Result<PathBuf> {
    if p.is_absolute() {
        Ok(p.to_path_buf())
    } else {
        Ok(std::env::current_dir()?.join(p))
    }
}
