use std::future::Future;
use std::pin::Pin;

use anyhow::Context as _;
use google_drive3::{
    common::Connector,
    hyper_rustls::{self, HttpsConnector},
    hyper_util::{self, client::legacy::connect::HttpConnector},
    yup_oauth2::{self},
    DriveHub,
};
use http_body_util::BodyExt as _;
use reqwest::Url;

use crate::downloadables::Downloadable;
use crate::Downloader;

pub(crate) type Hub = DriveHub<HttpsConnector<HttpConnector>>;
pub(crate) async fn drive_hub(
    flow_delegate: Option<Box<dyn yup_oauth2::authenticator_delegate::InstalledFlowDelegate>>,
    token_cache: &Option<std::path::PathBuf>,
) -> Hub {
    let secret = yup_oauth2::read_application_secret("clientsecret.json")
        .await
        .expect("clientsecret.json");
    let mut builder = yup_oauth2::InstalledFlowAuthenticator::builder(
        secret,
        if flow_delegate.is_some() {
            yup_oauth2::InstalledFlowReturnMethod::Interactive
        } else {
            yup_oauth2::InstalledFlowReturnMethod::HTTPRedirect
        },
    )
    .persist_tokens_to_disk(
        token_cache
            .to_owned()
            .unwrap_or_else(|| "tokencache.json".into()),
    );
    if let Some(delegate) = flow_delegate {
        builder = builder.flow_delegate(delegate);
    }
    let auth = builder.build().await.expect("InstalledFlowAuthenticator");

    let client = hyper_util::client::legacy::Client::builder(hyper_util::rt::TokioExecutor::new())
        .build(
            hyper_rustls::HttpsConnectorBuilder::new()
                .with_native_roots()
                .unwrap()
                .https_or_http()
                .enable_http1()
                .build(),
        );

    DriveHub::new(client, auth)
}

pub(crate) enum DriveUrl {
    File(String),
    Folder(String),

    Doc(String),
    Sheet(String),
}

impl DriveUrl {
    pub(crate) fn file(self) -> Option<String> {
        match self {
            DriveUrl::File(id) => Some(id),
            _ => None,
        }
    }
    pub(crate) fn folder(self) -> Option<String> {
        match self {
            DriveUrl::Folder(id) => Some(id),
            _ => None,
        }
    }
    pub(crate) fn doc(self) -> Option<String> {
        match self {
            DriveUrl::Doc(id) => Some(id),
            _ => None,
        }
    }
    pub(crate) fn sheet(self) -> Option<String> {
        match self {
            DriveUrl::Sheet(id) => Some(id),
            _ => None,
        }
    }
}

impl TryFrom<&str> for DriveUrl {
    type Error = anyhow::Error;

    fn try_from(url: &str) -> Result<Self, anyhow::Error> {
        let (_, _http, _dd, path) =
            lazy_regex::regex_captures!("(https?://)?(drive|docs).google.com/(.*)", url)
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "not a google drive url (expects drive.google.com or docs.google.com)"
                    )
                })?;
        lazy_regex::regex_switch! {
            path,
            r"(?<ftype>[^/]+)/d/(?<id>[^/]+).*" => match ftype {
                "file" => DriveUrl::File(id.to_string()),
                "document" => DriveUrl::Doc(id.to_string()),
                "spreadsheets" => DriveUrl::Sheet(id.to_string()),
                _ => return Err(anyhow::anyhow!("Unknown ftype: {ftype}"))
            }
            r"open\\?id=(?<id>[^/]+).*" => DriveUrl::File(id.to_string()),
            r"drive/folders/(?<id>[^/?]+).*" => DriveUrl::Folder(id.to_string())
        }
        .ok_or_else(|| anyhow::anyhow!("No drive paths found in {path}"))
    }
}

impl TryFrom<String> for DriveUrl {
    type Error = anyhow::Error;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        value.as_str().try_into()
    }
}

impl TryFrom<&Url> for DriveUrl {
    type Error = anyhow::Error;

    fn try_from(value: &Url) -> Result<Self, Self::Error> {
        value.to_string().try_into()
    }
}

pub(crate) struct DriveFile<'h>(pub &'h Hub);

impl<C: Connector> Downloadable<C> for DriveFile<'_> {
    fn matches(&self, url: &str) -> Option<String> {
        DriveUrl::try_from(url).ok().and_then(DriveUrl::file)
    }

    fn download<'a>(
        &'a self,
        id: String,
        downloader: &'a Downloader<'a>,
    ) -> Pin<Box<dyn Future<Output = Result<(), anyhow::Error>> + Send + 'a>> {
        Box::pin(async move {
            let (_, file_info) = self
                .0
                .files()
                .get(&id)
                .add_scope(google_drive3::api::Scope::Readonly)
                .doit()
                .await
                .context("While fetching file info")?;

            let (file_contents, _) = self
                .0
                .files()
                .get(&id)
                .add_scope(google_drive3::api::Scope::Readonly)
                .acknowledge_abuse(true)
                .param("alt", "media")
                .doit()
                .await
                .context("While fetching file")?;

            let final_filename =
                downloader.file_name(file_info.name.unwrap_or_else(|| "unknown.png".into()));

            downloader.save(
                final_filename,
                file_contents
                    .into_body()
                    .collect()
                    .await
                    .map(|value| value.to_bytes())?,
            )
        })
    }
}

pub(crate) struct DriveDirectory<'h> {
    pub(crate) hub: &'h Hub,
    pub(crate) nested: bool,
}

impl DriveDirectory<'_> {
    pub(crate) fn new(hub: &'_ Hub) -> DriveDirectory<'_> {
        DriveDirectory { hub, nested: false }
    }
}

impl<C: Connector> Downloadable<C> for DriveDirectory<'_> {
    fn matches(&self, url: &str) -> Option<String> {
        DriveUrl::try_from(url).ok().and_then(DriveUrl::folder)
    }

    fn download<'a>(
        &'a self,
        id: String,
        downloader: &'a Downloader<'a>,
    ) -> Pin<Box<dyn Future<Output = Result<(), anyhow::Error>> + Send + 'a>> {
        Box::pin(async move {
            let q = format!("'{id}' in parents");
            let (_, files) = self
                .hub
                .files()
                .list()
                .add_scope(google_drive3::api::Scope::Readonly)
                .q(&q)
                .doit()
                .await?;
            let dir = downloader.dir.join(downloader.base_name());

            let root = downloader.subdir(downloader.base_name());
            let downloader = if !self.nested {
                std::fs::create_dir_all(&dir).with_context(|| {
                    format!("While creating directory for {}", downloader.contrib)
                })?;
                &root
            } else {
                downloader
            };

            if let Some(files) = files.files {
                for file in files {
                    let id = file.id.unwrap_or_default();
                    let filename = file.name.unwrap_or_else(|| "unknown.png".into());

                    match file.mime_type.as_deref() {
                        Some("application/vnd.google-apps.folder") => {
                            let downloader = downloader.subdir(filename);
                            <DriveDirectory as Downloadable<C>>::download(
                                &DriveDirectory {
                                    hub: self.hub,
                                    nested: true,
                                },
                                id.clone(),
                                &downloader,
                            )
                            .await?
                        }
                        _ => {
                            let (response, _) = self
                                .hub
                                .files()
                                .get(&id)
                                .add_scope(google_drive3::api::Scope::Readonly)
                                .acknowledge_abuse(true)
                                .param("alt", "media")
                                .doit()
                                .await?;

                            let bytes = response
                                .into_body()
                                .collect()
                                .await
                                .map(|value| value.to_bytes())
                                .expect("");

                            downloader.save(filename, bytes)?;
                        }
                    }
                }
            }

            Ok(())
        })
    }
}

pub(crate) struct DriveDocument<'h>(pub &'h Hub);

impl<C: Connector> Downloadable<C> for DriveDocument<'_> {
    fn matches(&self, url: &str) -> Option<String> {
        DriveUrl::try_from(url).ok().and_then(DriveUrl::doc)
    }

    fn download<'a>(
        &'a self,
        id: String,
        downloader: &'a Downloader<'a>,
    ) -> Pin<Box<dyn Future<Output = Result<(), anyhow::Error>> + Send + 'a>> {
        Box::pin(async move {
            let response = self
                .0
                .files()
                .export(&id, "application/rtf")
                .add_scope(google_drive3::api::Scope::Readonly)
                .doit()
                .await?;

            let final_filename = downloader.file_name("file.rtf");

            downloader.save(
                final_filename,
                response
                    .into_body()
                    .collect()
                    .await
                    .map(|value| value.to_bytes())?,
            )
        })
    }
}
