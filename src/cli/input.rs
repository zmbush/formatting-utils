use std::fs::File;
use std::io::Cursor;
use std::path::PathBuf;

use anyhow::{anyhow, Context as _};
use bytes::Bytes;
use reqwest::Url;

use crate::gdrive;

#[derive(Debug, Clone)]
pub(crate) enum FileInput {
    Local(PathBuf),
    Remote(Url),
}

impl std::str::FromStr for FileInput {
    type Err = !;

    fn from_str(s: &str) -> Result<Self, !> {
        if let Ok(url) = Url::parse(s) {
            if url.scheme().len() > 1 {
                return Ok(FileInput::Remote(url));
            }
        }
        Ok(FileInput::Local(PathBuf::from(s)))
    }
}

pub(crate) enum InputReader {
    Local(File),
    Remote(Cursor<Bytes>),
}

impl std::io::Read for InputReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            InputReader::Local(file) => file.read(buf),
            InputReader::Remote(bytes) => bytes.read(buf),
        }
    }
}

impl FileInput {
    pub async fn name(&self, drive_hub: &gdrive::Hub) -> Result<String, anyhow::Error> {
        match self {
            FileInput::Local(path_buf) => Ok(path_buf
                .file_stem()
                .expect("no file stem")
                .to_string_lossy()
                .to_string()),
            FileInput::Remote(url) => {
                let id = url
                    .path()
                    .strip_prefix("/spreadsheets/d/")
                    .expect("not a spreadsheet url")
                    .split('/')
                    .next()
                    .expect("there should always be one");
                let (_, file_info) = drive_hub
                    .files()
                    .get(id)
                    .add_scope(google_drive3::api::Scope::Readonly)
                    .doit()
                    .await
                    .context("While fetching file info")?;
                Ok(file_info.name.unwrap_or(id.to_string()))
            }
        }
    }

    pub(crate) async fn output_dir(
        &self,
        drive_hub: &gdrive::Hub,
    ) -> Result<PathBuf, anyhow::Error> {
        let mut output_dir = PathBuf::new();
        output_dir.push("outputs");
        output_dir.push(self.name(drive_hub).await?);
        Ok(output_dir)
    }

    pub(crate) async fn csv_reader(&self) -> Result<csv::Reader<InputReader>, anyhow::Error> {
        Ok(match self {
            FileInput::Local(path_buf) => {
                csv::ReaderBuilder::default().from_reader(InputReader::Local(File::open(path_buf)?))
            }
            FileInput::Remote(url) => {
                let id = url
                    .path()
                    .strip_prefix("/spreadsheets/d/")
                    .ok_or_else(|| anyhow!("Not a spreadsheets url"))?
                    .split('/')
                    .next()
                    .expect("there should always be one");
                let url =
                    format!("https://docs.google.com/spreadsheets/d/{id}/gviz/tq?tqx=out:csv");
                let response = reqwest::get(url).await?;
                csv::ReaderBuilder::default()
                    .from_reader(InputReader::Remote(Cursor::new(response.bytes().await?)))
            }
        })
    }
}
