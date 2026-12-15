# leetcode-dump

`leetcode-dump` exports your accepted LeetCode solutions and can turn the export into a static website. It is a Rust command-line application with two executable names: `leetcode-dump` and `lcd`.

## Features

- Downloads accepted submissions and problem statements, notes, difficulty, and topic tags.
- Keeps the fastest accepted submission for each problem and programming language (newer submission wins a runtime tie).
- Writes solution files with runtime and memory statistics, unless pure mode is enabled.
- Caches submission metadata to make later runs incremental.
- Transforms an export into Markdown pages or builds a static site with problem navigation, search, and syntax highlighting.

## Requirements

- Rust 1.88 or later (the version specified by the project manifest).
- A signed-in LeetCode session to download submissions.

## Build

Build the executables from the project directory:

```sh
cargo build --release
```

The resulting binaries are `target/release/leetcode-dump` and `target/release/lcd`. You can also use `cargo run --release --` in the examples below instead of the binary name.

## Authentication

Downloading requires the value of your LeetCode `LEETCODE_SESSION` cookie. Obtain it from your signed-in browser session and provide it through the environment or `--session`:

```sh
export LEETCODE_SESSION='your-session-cookie-value'
```

The application also loads a `.env` file from the current directory. Keep your session private: do not commit it, publish it, or share it. A session can expire; if authentication fails, provide a current cookie.

## Quick start

Download solutions into `leetcode/` (the default output directory):

```sh
leetcode-dump
```

Or choose an output directory and timezone explicitly:

```sh
leetcode-dump --output leetcode --timezone UTC
```

Build the default static site from that export:

```sh
leetcode-dump build --source leetcode --output site
```

The generated site is a static directory and can be served by any static web host. The default builder does not require a separate site framework.

## Commands

Running `leetcode-dump` without a subcommand downloads solutions. The available subcommands are:

| Command | Description | Defaults |
| --- | --- | --- |
| `leetcode-dump` | Download accepted submissions and generate an export | Output: `leetcode` |
| `leetcode-dump transform` | Convert an export into Markdown pages | Source: `leetcode`; output: `site-source` |
| `leetcode-dump build` | Transform an export and build a static site | Source: `leetcode`; output: `site` |

You can inspect all flags and their short forms with:

```sh
leetcode-dump --help
leetcode-dump build --help
leetcode-dump transform --help
```

### Download options

| Option | Default | Description |
| --- | --- | --- |
| `--session`, `-s` | `LEETCODE_SESSION` environment variable | LeetCode session cookie value |
| `--output`, `-o` | `leetcode` | Export directory |
| `--clean`, `-c` | Off | Remove the existing export directory before downloading |
| `--limit`, `-l` | `20/10` | Maximum requests per time window, in `<requests>/<seconds>` format |
| `--timezone`, `-t` | `Asia/Taipei` | Timezone used for submission dates and the export's last-updated time |
| `--pure`, `-p` | Off | Omit the metadata comments prepended to solution files |
| `--template`, `-T` | Built-in index template | Custom Markdown template for the export's root `README.md` |
| `--retry`, `-r` | `3` | Number of attempts for retried requests |
| `--verbose`, `-v` | On | Show progress; can be set explicitly, for example `--verbose false` |

`--clean` deletes the selected export directory before the download. Use it only when you intend to replace that directory and its contents.

### Transform and build options

Both subcommands accept `--source` (or `-s`), `--output` (or `-o`), `--template` (or `-T`), and `--verbose` (or `-v`). Their source and output defaults are listed in the command table above. The template option selects the template used for each problem page.

`transform` requires that its output directory does not already exist. `build` replaces its selected output directory if it exists.

`build` additionally accepts `--config` (or `-c`) for a JSON file with site overrides, for example:

```json
{
  "title": "My LeetCode Solutions",
  "base": "/solutions/",
  "description": "An archive of accepted solutions"
}
```

Pass the file with `--config site.json`.

## Generated files

An export directory contains:

- `README.md`: an index of downloaded problems, with LeetCode links, difficulty, tags, and solution links.
- One directory per problem, containing `README.md` (the problem statement), `NOTE.md`, and solution source files named by problem slug and language extension (for example, `two-sum.rs`).
- `.cache.json`: cached submission metadata used to avoid rescanning older submissions on later runs.
- `.config.json` (optional): a JSON object with a `skip` array of submission IDs to exclude, such as `{"skip": [12345, 12346]}`.

Only accepted submissions are considered. Premium-only problems are skipped for accounts that do not have premium access. If more than one accepted submission exists for a problem and language, the fastest one is exported.

`transform` writes a root `README.md` and an `index.md` page in a directory for each problem. `build` generates a static site containing HTML pages, styles, a client-side search interface, and `assets/search-index.json`. Code blocks are syntax-highlighted at build time with the GitHub Light theme, and four-space indentation is normalized to two spaces.

## Templates and site settings

The built-in templates are in `template/`. The download `--template` customizes the root export index; the `transform` and `build` `--template` options customize individual problem pages. Templates use MiniJinja syntax. The index template receives `username`, `card`, `table`, and `last_update`; problem-page templates receive `title`, `problem`, `note`, and `code` (a list of language and solution pairs).

The site builder reads `title`, `base`, and `description` from the JSON config. It can also use `GITHUB_REPOSITORY` to infer a title and base path, and `CNAME` to write a `CNAME` file into the site output.

## Development

Run the test suite with:

```sh
cargo test
```

The integration tests exercise HTML-to-Markdown conversion and the dump, transform, and build pipeline using a mocked LeetCode API.

## License

This project is distributed under the MIT license; see [LICENSE](LICENSE).