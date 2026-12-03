#![deny(unused)]

mod cli;
mod downloadables;
mod gui;
mod rtf;

use std::{
    borrow::Cow,
    collections::HashMap,
    fs::File,
    io::Write as _,
    path::PathBuf,
    process::{Command, Stdio},
    sync::Arc,
};

use anyhow::Context as _;
use clap::Parser;
use eframe::egui;
use indicatif::{ProgressBar, ProgressStyle};
use lazy_regex::lazy_regex;

use crate::{
    cli::{Commands, GrabSocials, SharedArgs},
    downloadables::gdrive,
};

#[derive(Copy, Clone)]
struct DownloaderContext<'a> {
    global_prefix: &'a str,
    global_suffix: &'a str,
}

struct Downloader<'a> {
    dir: PathBuf,
    ctx: DownloaderContext<'a>,
    extra_info: &'a str,
    contrib: &'a str,
    suffix: &'a str,
}

impl Downloader<'_> {
    fn convert_and_save<F, D>(
        &self,
        file_name: F,
        data: D,
        from: &str,
        to: &str,
    ) -> Result<(), anyhow::Error>
    where
        F: AsRef<std::ffi::OsStr>,
        D: AsRef<[u8]>,
    {
        let mut cmd = Command::new("pandoc")
            .args(["-s", "-f", from, "-t", to])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .context("Couldn't start pandoc")?;

        cmd.stdin
            .as_mut()
            .expect("Can't get stdin pipe")
            .write_all(data.as_ref())
            .context("Couldn't write to pandoc stdin")?;
        let output = cmd
            .wait_with_output()
            .context("while getting pandoc output")?;

        let data = output.stdout;
        self.save(file_name, data)
    }

    fn save<F, D>(&self, file_name: F, data: D) -> Result<(), anyhow::Error>
    where
        F: AsRef<std::ffi::OsStr>,
        D: AsRef<[u8]>,
    {
        std::fs::create_dir_all(&self.dir).with_context(|| {
            format!("Could not create containing folder {}", self.dir.display())
        })?;
        let final_filename = self.dir.join(file_name.as_ref());
        let mut file = File::create(&final_filename)
            .with_context(|| format!("While opening {}", final_filename.display()))?;
        let mut content = std::io::Cursor::new(data);
        std::io::copy(&mut content, &mut file)?;
        Ok(())
    }

    fn base_name(&self) -> String {
        format!(
            "{prefix}{contrib}{extra} - {column_suffix}{global_suffix}",
            prefix = self.ctx.global_prefix,
            contrib = self.contrib,
            column_suffix = self.suffix,
            extra = self.extra_info,
            global_suffix = self.ctx.global_suffix,
        )
        .replace(['/', '\\'], "_")
    }

    fn file_name<F: AsRef<std::path::Path>>(&self, filename: F) -> String {
        format!(
            "{}.{}",
            self.base_name(),
            filename
                .as_ref()
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or("png")
        )
    }

    fn subdir<D: AsRef<std::path::Path>>(&'_ self, dir: D) -> Downloader<'_> {
        Downloader {
            dir: self.dir.join(dir.as_ref()),

            ..*self
        }
    }
}

async fn do_download(
    token_cache: Arc<Option<PathBuf>>,
    shared_args: Arc<SharedArgs>,
    download_images: cli::DownloadImages,
) -> Result<(), anyhow::Error> {
    let bar = ProgressBar::new(10_000).with_style(
        ProgressStyle::with_template("[{elapsed_precise}]{msg} {wide_bar:.cyan/blue} {percent}%")
            .expect("bad ProgressStyle"),
    );
    let (tx, rx) = std::sync::mpsc::channel();

    let dl = tokio::spawn(async move {
        let hub = gdrive::drive_hub(None, &token_cache).await;
        let tx2 = tx.clone();
        let fetch_failures =
            downloadables::download(&shared_args, &download_images, &hub, |status| {
                let _ = tx.send(Some(status.clone()));
            })
            .await
            .expect("failed to download images");
        let _ = tx2.send(None);

        fetch_failures
    });

    while let Ok(status) = rx.recv() {
        if let Some(status) = status {
            bar.set_position(((status.done as f32 / status.total as f32) * 10_000.0) as u64);
            let mut msg = String::new();
            if let Some(creator) = status.creator {
                msg += &creator;
            }
            if let Some(column) = status.column {
                msg += &format!("({column})");
            }
            if !msg.is_empty() {
                msg = format!(" {msg}");
            }
            bar.set_message(msg);
        } else {
            bar.finish_with_message(" Download Complete");
            break;
        }
    }
    let fetch_failures = dl.await?;
    if !fetch_failures.is_empty() {
        println!("\n\nFetch Failures:")
    }
    for downloadables::FetchFailure { filename, url } in fetch_failures {
        println!("{filename}: {url}",);
    }
    Ok(())
}

async fn do_socials(
    token_cache: Arc<Option<PathBuf>>,
    shared_args: Arc<SharedArgs>,
    grab_socials: GrabSocials,
) -> Result<(), anyhow::Error> {
    let SharedArgs {
        creator_column,
        file,
    } = shared_args.as_ref();
    let GrabSocials {
        position_column,
        social_column,
        logo_font,
    } = grab_socials;
    let hub = gdrive::drive_hub(None, &token_cache).await;
    let rows = file
        .csv_reader()
        .await?
        .deserialize::<HashMap<String, String>>()
        .collect::<Vec<_>>();
    let mut output = file.output_dir(&hub).await?;
    output.push("Credits.rtf");
    let mut file = File::create(output)?;

    let mut rtf = rtf::File::default();
    let base_font = rtf.font(rtf::FontSpec::with_family("swiss", "Arial"));
    let logo_font = rtf.font(rtf::FontSpec::new(
        logo_font
            .clone()
            .map(Cow::Owned)
            .unwrap_or(Cow::Borrowed("socialslogos15")),
    ));

    for row in rows {
        let row = row?;
        let contrib = &row[creator_column];
        let position = &row[&position_column];

        rtf.part(base_font, format!("{contrib} ({position})"));
        rtf.br();

        for col in &social_column {
            let link = &row[col];
            if link.trim().is_empty() {
                continue;
            }
            let (icon, name) = social_link(link);
            rtf.plain_part("  ");
            rtf.part(logo_font, icon);
            rtf.part(base_font, format!(" {name}"));
            rtf.br();
        }
        rtf.br();
    }
    writeln!(file, "{rtf}")?;
    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), anyhow::Error> {
    let cli = cli::Cli::parse();
    match cli.cmd {
        None => {
            // GUI!
            let options = eframe::NativeOptions {
                viewport: egui::ViewportBuilder::default().with_inner_size([640.0, 240.0]),
                ..Default::default()
            };
            Ok(eframe::run_native(
                "Formatting Utils",
                options,
                Box::new(|_cc| Ok(Box::new(gui::Ui::from_token_cache(cli.token_cache)))),
            )
            .map_err(|e| anyhow::anyhow!("E: {e:?}"))?)
        }
        Some(Commands::DownloadImages {
            shared: shared_args,
            inner: download_images,
        }) => {
            do_download(
                Arc::new(cli.token_cache),
                Arc::new(shared_args),
                download_images,
            )
            .await
        }
        Some(Commands::GrabSocials {
            shared: shared_args,
            inner: grab_socials,
        }) => {
            do_socials(
                Arc::new(cli.token_cache),
                Arc::new(shared_args),
                grab_socials,
            )
            .await
        }
        Some(Commands::Batch { shared, dl, grab }) => {
            let token_cache = Arc::new(cli.token_cache);
            let shared = Arc::new(shared);
            do_socials(token_cache.clone(), shared.clone(), grab).await?;
            do_download(token_cache, shared, dl).await?;

            Ok(())
        }
    }
}

static MAPPINGS: [(lazy_regex::Lazy<regex::Regex>, usize, &str); 9] = [
    (
        lazy_regex!("(https?://)?www.instagram.com/([^/?&]*)"),
        2,
        "i",
    ),
    (lazy_regex!("(https?://)(x|twitter).com/([^/?&]*)"), 3, "t"),
    (lazy_regex!("(https?://)?www.tumblr.com/([^/?&]*)"), 2, "T"),
    (lazy_regex!("(https?://)?([^.]*).tumblr.com"), 2, "T"),
    (
        lazy_regex!("(https?://)?(archiveofourown|ao3).org/users/([^/?&]*)"),
        3,
        "a",
    ),
    (
        lazy_regex!("(https?://)?bsky.app/profile/([^/?&]*).bsky.social"),
        2,
        "b",
    ),
    (
        lazy_regex!("(https?://)?bsky.app/profile/([^/?&]*)"),
        2,
        "b",
    ),
    (lazy_regex!("(https?://)?(.*).carrd.co"), 2, "C"),
    (lazy_regex!("(https?://)?(.*pixiv.net.*)"), 2, "p"),
];
fn social_link(s: &str) -> (&'static str, String) {
    for (re, index, prefix) in &MAPPINGS {
        if let Some(caps) = re.captures(s) {
            return (prefix, caps[*index].to_string());
        }
    }

    ("I", s.to_string())
}
