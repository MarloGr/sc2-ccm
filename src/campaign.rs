use std::{fmt, path::PathBuf};

use clap::ValueEnum;

#[derive(Clone, Copy, Debug, Eq, PartialEq, ValueEnum)]
pub enum Campaign {
    Wol,
    Hots,
    Lotv,
    Nco,
}

impl Campaign {
    pub const ALL: [Self; 4] = [Self::Wol, Self::Hots, Self::Lotv, Self::Nco];
    pub const RESERVED: [&str; 4] = ["swarm", "void", "voidprologue", "nova"];

    pub fn name(self) -> &'static str {
        match self {
            Self::Wol => "Wings of Liberty",
            Self::Hots => "Heart of the Swarm",
            Self::Lotv => "Legacy of the Void",
            Self::Nco => "Nova Covert Ops",
        }
    }

    pub fn abbreviation(self) -> &'static str {
        match self {
            Self::Wol => "WoL",
            Self::Hots => "HotS",
            Self::Lotv => "LotV",
            Self::Nco => "NCO",
        }
    }

    pub fn folder(self) -> Option<&'static str> {
        match self {
            Self::Wol => None,
            Self::Hots => Some("swarm"),
            Self::Lotv => Some("void"),
            Self::Nco => Some("nova"),
        }
    }

    pub fn from_metadata(value: &str) -> Option<Self> {
        let value = value.to_ascii_lowercase();
        [
            (Self::Wol, &["wings", "liberty", "wol"][..]),
            (Self::Hots, &["heart", "swarm", "hots"]),
            (Self::Lotv, &["legacy", "void", "lotv"]),
            (Self::Nco, &["nova", "covert", "ops", "nco"]),
        ]
        .into_iter()
        .find_map(|(campaign, terms)| {
            terms
                .iter()
                .any(|term| value.contains(term))
                .then_some(campaign)
        })
    }
}

impl fmt::Display for Campaign {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.to_possible_value().unwrap().get_name())
    }
}

#[derive(Clone, Debug, Default)]
pub struct Metadata(Vec<(String, String)>);

impl Metadata {
    pub fn parse(text: &str) -> Self {
        let mut metadata = Self::default();
        for (key, value) in text
            .trim_start_matches('\u{feff}')
            .lines()
            .filter_map(|line| line.split_once('='))
        {
            let key = key.trim().to_lowercase();
            let value = value.trim().to_owned();
            if let Some((_, old)) = metadata.0.iter_mut().find(|(existing, _)| *existing == key) {
                *old = value;
            } else {
                metadata.0.push((key, value));
            }
        }
        metadata
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value.as_str())
    }

    pub fn title(&self) -> &str {
        self.get("title")
            .filter(|title| !title.is_empty())
            .unwrap_or("Untitled")
    }

    pub fn fields(&self) -> &[(String, String)] {
        &self.0
    }

    pub fn same_fields(&self, other: &Self) -> bool {
        self.0.len() == other.0.len()
            && self
                .0
                .iter()
                .all(|(key, value)| other.get(key) == Some(value.as_str()))
    }
}

#[derive(Debug)]
pub struct Package {
    pub path: PathBuf,
    pub campaign: Campaign,
    pub metadata: Metadata,
}
