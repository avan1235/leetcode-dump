use std::fs;

use leetcode_dump::build::build;
use leetcode_dump::dump::{dump, DumpOptions};
use leetcode_dump::html::html_to_markdown;
use leetcode_dump::transform::{fix_root_readme, slugify_problem_dir, transform};
use leetcode_dump::utils::{encode_uri, ext_to_lang, lang_to_ext, readable_memory};
use serde_json::json;
use tempfile::tempdir;
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[test]
fn test_utils_and_html_conversion() {
    assert_eq!(readable_memory(512.0), "512.00 B");
    assert_eq!(readable_memory(14_200_000.0), "14.20 MB");
    assert_eq!(lang_to_ext("python3"), ".py3");
    assert_eq!(lang_to_ext("rust"), ".rs");
    assert_eq!(ext_to_lang("py3"), "python3");
    assert_eq!(
        encode_uri("./1. Two Sum/two-sum.rs"),
        "./1.%20Two%20Sum/two-sum.rs"
    );

    let html = "<p>Given <code>nums</code> with <code>10<sup>5</sup></code> elements:</p><pre><strong>Input:</strong> nums = [2,7]\n```edge```</pre>";
    let md = html_to_markdown(html);
    assert!(md.contains("`10^5`") || md.contains("10^5"));
    assert!(md.contains("```\nInput: nums = [2,7]\n\\`\\`\\`edge\\`\\`\\`\n```"));
}

#[test]
fn test_slug_and_readme_link_rewriting() {
    assert_eq!(
        slugify_problem_dir("118. Pascal's Triangle"),
        "118-pascals-triangle"
    );

    let toc = "| [1. Two Sum](./1.%20Two%20Sum) [🔗](https://leetcode.com/problems/two-sum/) | Easy | `Array` | [cpp](./1.%20Two%20Sum/two-sum.cpp) \\| [rust](./1.%20Two%20Sum/two-sum.rs) |";
    let fixed = fix_root_readme(toc);
    assert!(fixed.contains("[1. Two Sum](./1-two-sum)"));
    assert!(fixed.contains("[cpp](./1-two-sum/#cpp)"));
    assert!(fixed.contains("[rust](./1-two-sum/#rs)"));
    assert!(fixed.contains("(https://leetcode.com/problems/two-sum/)"));
}

#[tokio::test]
async fn test_end_to_end_dump_transform_and_build() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/graphql"))
        .respond_with(ResponseTemplate::new(200))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/graphql"))
        .and(body_string_contains("userStatus"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {
                "userStatus": {
                    "isSignedIn": true,
                    "isPremium": false,
                    "username": "alice"
                }
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/graphql"))
        .and(body_string_contains("submissionList"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {
                "submissionList": {
                    "hasNext": false,
                    "submissions": [
                        {
                            "id": "103",
                            "titleSlug": "two-sum",
                            "status": 11,
                            "statusDisplay": "Wrong Answer",
                            "lang": "rust",
                            "runtime": "0 ms",
                            "timestamp": "1700000400"
                        },
                        {
                            "id": "102",
                            "titleSlug": "two-sum",
                            "status": 10,
                            "statusDisplay": "Accepted",
                            "lang": "rust",
                            "runtime": "4 ms",
                            "timestamp": "1700000200"
                        },
                        {
                            "id": "101",
                            "titleSlug": "two-sum",
                            "status": 10,
                            "statusDisplay": "Accepted",
                            "lang": "rust",
                            "runtime": "8 ms",
                            "timestamp": "1700000300"
                        }
                    ]
                }
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/graphql"))
        .and(body_string_contains("question("))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {
                "question": {
                    "questionFrontendId": "1",
                    "title": "Two Sum",
                    "titleSlug": "two-sum",
                    "isPaidOnly": false,
                    "difficulty": "Easy",
                    "content": "<p>Find two numbers adding up to <code>target</code> (10<sup>4</sup>).</p>",
                    "note": "Use a hash map.",
                    "topicTags": [{ "name": "Array" }, { "name": "Hash Table" }]
                }
            }
        })))
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/graphql"))
        .and(body_string_contains("submissionDetails"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {
                "submissionDetails": {
                    "runtime": 4,
                    "runtimePercentile": 98.5,
                    "memory": 2150000,
                    "memoryPercentile": 87.25,
                    "code": "impl Solution {\n    pub fn two_sum() {}\n}\n"
                }
            }
        })))
        .mount(&server)
        .await;

    let tmp = tempdir().unwrap();
    let dump_dir = tmp.path().join("leetcode");
    let site_source_dir = tmp.path().join("site-source");
    let site_dir = tmp.path().join("site");

    dump(DumpOptions {
        session: "fake-jwt-session".to_string(),
        output: dump_dir.clone(),
        clean: true,
        limit: "50/1".to_string(),
        timezone: "Asia/Taipei".to_string(),
        pure: false,
        retry: 1,
        verbose: false,
        template_path: None,
        base_url: Some(server.uri()),
    })
    .await
    .unwrap();

    let rs_solution = fs::read_to_string(dump_dir.join("1. Two Sum").join("two-sum.rs")).unwrap();
    assert!(rs_solution.contains("// 1. Two Sum"));
    assert!(rs_solution.contains("Runtime: 4 ms (98.50%) Memory: 2.15 MB (87.25%)"));
    assert!(rs_solution.contains("pub fn two_sum()"));

    let note = fs::read_to_string(dump_dir.join("1. Two Sum").join("NOTE.md")).unwrap();
    assert_eq!(note, "Use a hash map.");

    assert!(dump_dir.join(".cache.json").exists());

    transform(&dump_dir, &site_source_dir, None, false).unwrap();
    let doc_md = fs::read_to_string(site_source_dir.join("1-two-sum").join("index.md")).unwrap();
    assert!(doc_md.contains("### RS"));
    assert!(doc_md.contains("## Solution\n\nUse a hash map."));

    build(&dump_dir, &site_dir, None, None, false).unwrap();
    let problem_html = fs::read_to_string(site_dir.join("1-two-sum").join("index.html")).unwrap();
    assert!(problem_html.contains("<h3 id=\"rs\">RS</h3>"));
    assert!(problem_html.contains("language-rust"));
    assert!(
        problem_html.contains("<span"),
        "solution code should be syntax-highlighted"
    );
    assert!(site_dir.join("assets").join("search-index.json").exists());
}
