use std::{borrow::Cow, fmt::Display};

#[derive(Default, Debug, Clone)]
pub(crate) struct File {
    fonts: Vec<Font>,
    parts: Vec<Part>,
}

impl File {
    pub(crate) fn font(&mut self, spec: FontSpec) -> FontRef {
        let i = self.fonts.len();
        self.fonts.push(Font { index: i, spec });
        FontRef(i)
    }

    pub(crate) fn part<S: Into<String>>(&mut self, font: FontRef, contents: S) {
        self.parts.push(Part::Text(TextPart {
            font: Some(font),
            contents: contents.into(),
        }));
    }

    pub(crate) fn plain_part<S: Into<String>>(&mut self, contents: S) {
        self.parts.push(Part::Text(TextPart {
            font: None,
            contents: contents.into(),
        }))
    }

    pub(crate) fn br(&mut self) {
        self.parts.push(Part::ParagraphBreak);
    }
}

impl Display for File {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, r#"{{\rtf1\ansi\deff0{{\fonttbl"#)?;
        for font in &self.fonts {
            write!(f, "{font}")?;
        }
        writeln!(f, "}}")?;
        for part in &self.parts {
            write!(f, "{part}")?;
        }
        write!(f, "}}")
    }
}

#[derive(Debug, Clone)]
pub(crate) struct FontSpec {
    family: Option<Cow<'static, str>>,
    name: Cow<'static, str>,
}

impl FontSpec {
    pub(crate) fn with_family(
        family: impl Into<Cow<'static, str>>,
        name: impl Into<Cow<'static, str>>,
    ) -> Self {
        Self {
            family: Some(family.into()),
            name: name.into(),
        }
    }

    pub(crate) fn new(name: impl Into<Cow<'static, str>>) -> Self {
        Self {
            family: None,
            name: name.into(),
        }
    }
}

impl Display for FontSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "\\f{} ", self.family.as_deref().unwrap_or("nil"))?;
        write!(f, "{}", self.name)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Font {
    index: usize,
    spec: FontSpec,
}

impl Display for Font {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{{\\f{} ", self.index)?;
        write!(f, "{};}}", self.spec)
    }
}

#[derive(Debug, Copy, Clone)]
pub(crate) struct FontRef(usize);

impl Display for FontRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "\\f{} ", self.0)
    }
}

#[derive(Debug, Clone)]
pub(crate) enum Part {
    Text(TextPart),
    ParagraphBreak,
}

impl Display for Part {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Part::Text(text_part) => text_part.fmt(f),
            Part::ParagraphBreak => write!(f, "\\par\n\\pard \\plain "),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct TextPart {
    font: Option<FontRef>,
    contents: String,
}

impl Display for TextPart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, r#"{{"#)?;
        if let Some(font) = &self.font {
            write!(f, r#"{font}"#)?;
        }
        write!(f, "{}}}", self.contents)
    }
}
