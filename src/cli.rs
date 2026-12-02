use std::path::PathBuf;

use anyhow::anyhow;
use clap::{Args, Parser, Subcommand};

pub(crate) mod input;

#[derive(Parser, Debug)]
#[command(version, about, long_about = None)]
pub(crate) struct Cli {
    #[command(subcommand)]
    pub(crate) cmd: Option<Commands>,

    #[arg(long)]
    pub(crate) token_cache: Option<PathBuf>,
}

#[derive(Clone, Debug)]
pub(crate) struct ImageColumn {
    pub(crate) column: String,
    pub(crate) suffix: String,
}

pub(crate) fn parse_image_column(c: &str) -> Result<ImageColumn, anyhow::Error> {
    if let Some((column, suffix)) = c.rsplit_once(":") {
        Ok(ImageColumn {
            column: column.to_string(),
            suffix: suffix.to_string(),
        })
    } else {
        Err(anyhow!("Invalid format for image column: {c}"))
    }
}

#[derive(Args, Debug)]
pub(crate) struct SharedArgs {
    #[arg(short, long)]
    pub(crate) creator_column: String,

    pub(crate) file: input::FileInput,
}

#[derive(Args, Debug)]
pub(crate) struct DownloadImages {
    #[arg(short, long)]
    pub(crate) extra_info_column: Option<String>,

    #[arg(short, long, value_parser = parse_image_column)]
    pub(crate) image_column: Vec<ImageColumn>,

    #[arg(short, long)]
    pub(crate) prefix: Option<String>,

    #[arg(short, long)]
    pub(crate) suffix: Option<String>,
}

#[derive(Args, Debug)]
pub(crate) struct GrabSocials {
    #[arg(short, long)]
    pub(crate) position_column: String,

    #[arg(short, long)]
    pub(crate) social_column: Vec<String>,

    #[arg(short, long)]
    pub(crate) logo_font: Option<String>,
}

#[derive(Subcommand, Debug)]
pub(crate) enum Commands {
    DownloadImages {
        #[command(flatten)]
        shared: SharedArgs,
        #[command(flatten)]
        inner: DownloadImages,
    },
    GrabSocials {
        #[command(flatten)]
        shared: SharedArgs,
        #[command(flatten)]
        inner: GrabSocials,
    },

    Batch {
        #[command(flatten)]
        shared: SharedArgs,
        #[command(flatten)]
        dl: DownloadImages,
        #[command(flatten)]
        grab: GrabSocials,
    },
}
