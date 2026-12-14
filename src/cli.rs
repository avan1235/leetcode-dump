use std::path::PathBuf;

use anyhow::Result;
use clap::{ArgAction, Parser, Subcommand};
use console::style;

use crate::build::build;
use crate::dump::{dump, DumpOptions};
use crate::transform::transform;
use crate::utils::get_package_meta;

#[derive(Debug, Parser)]
#[command(
    name = "leetcode-dump",
    disable_version_flag = true,
    args_conflicts_with_subcommands = true,
    subcommand_precedence_over_arg = true,
    about = "Dump your LeetCode solutions, and generate a static website to show them."
)]
pub struct Cli {
    /// Output the version number
    #[arg(short = 'V', long = "version", action = ArgAction::SetTrue)]
    pub version: bool,

    /// Your LeetCode Session
    #[arg(short = 's', long = "session", env = "LEETCODE_SESSION")]
    pub session: Option<String>,

    /// Output Dir
    #[arg(short = 'o', long = "output", default_value = "leetcode")]
    pub output: PathBuf,

    /// Clear Output Dir Before Start
    #[arg(short = 'c', long = "clean", default_value_t = false)]
    pub clean: bool,

    /// Rate Limit <req>/<sec>
    #[arg(short = 'l', long = "limit", default_value = "20/10")]
    pub limit: String,

    /// Your Timezone
    #[arg(short = 't', long = "timezone", default_value = "Asia/Taipei")]
    pub timezone: String,

    /// Pure Mode, No Additional Informations to Add
    #[arg(short = 'p', long = "pure", default_value_t = false)]
    pub pure: bool,

    /// Template File for markdown index page
    #[arg(short = 'T', long = "template")]
    pub template: Option<PathBuf>,

    /// Times to Retry When Fail
    #[arg(short = 'r', long = "retry", default_value_t = 3)]
    pub retry: usize,

    /// Verbose Mode
    #[arg(
        short = 'v',
        long = "verbose",
        value_name = "bool",
        num_args = 0..=1,
        default_value_t = true,
        default_missing_value = "true",
        action = ArgAction::Set
    )]
    pub verbose: bool,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Build static site from dumped solutions
    Build {
        /// Source Dir
        #[arg(short = 's', long = "source", default_value = "leetcode")]
        source: PathBuf,

        /// Output Dir
        #[arg(short = 'o', long = "output", default_value = "site")]
        output: PathBuf,

        /// Vuepress / Site Config Path
        #[arg(short = 'c', long = "config")]
        config: Option<PathBuf>,

        /// Template File for every document page
        #[arg(short = 'T', long = "template")]
        template: Option<PathBuf>,

        /// Verbose Mode
        #[arg(
            short = 'v',
            long = "verbose",
            value_name = "bool",
            num_args = 0..=1,
            default_value_t = true,
            default_missing_value = "true",
            action = ArgAction::Set
        )]
        verbose: bool,
    },

    /// Transform dumped solutions to a Vuepress source
    Transform {
        /// Source Dir
        #[arg(short = 's', long = "source", default_value = "leetcode")]
        source: PathBuf,

        /// Output Dir
        #[arg(short = 'o', long = "output", default_value = "site-source")]
        output: PathBuf,

        /// Template File for every document page
        #[arg(short = 'T', long = "template")]
        template: Option<PathBuf>,

        /// Verbose Mode
        #[arg(
            short = 'v',
            long = "verbose",
            value_name = "bool",
            num_args = 0..=1,
            default_value_t = true,
            default_missing_value = "true",
            action = ArgAction::Set
        )]
        verbose: bool,
    },
}

pub async fn run() -> Result<()> {
    let _ = dotenvy::dotenv();
    let cli = Cli::parse();

    if cli.version {
        let meta = get_package_meta();
        println!(
            "{} {}",
            style(meta.name).cyan().bright(),
            style(format!("v{}", meta.version)).yellow().bright()
        );
        return Ok(());
    }

    match cli.command {
        Some(Commands::Build {
            source,
            output,
            config,
            template,
            verbose,
        }) => {
            build(
                &source,
                &output,
                template.as_deref(),
                config.as_deref(),
                verbose,
            )?;
        }
        Some(Commands::Transform {
            source,
            output,
            template,
            verbose,
        }) => {
            transform(&source, &output, template.as_deref(), verbose)?;
        }
        None => {
            let session = cli.session.unwrap_or_default();
            dump(DumpOptions {
                session,
                output: cli.output,
                clean: cli.clean,
                limit: cli.limit,
                timezone: cli.timezone,
                pure: cli.pure,
                retry: cli.retry,
                verbose: cli.verbose,
                template_path: cli.template,
                base_url: None,
            })
            .await?;
        }
    }

    Ok(())
}
