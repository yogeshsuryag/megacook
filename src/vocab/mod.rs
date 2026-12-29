//! Persistent personal vocabulary store for megacook.
//! Defaults to Lauren Tan (@poteto)'s 43 terms and grows as the user accepts
//! novel AI-suggested terms or adds custom entries.

pub mod builtin;

use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Category {
    Engineering,
    GameDesign,
    Custom,
}

impl Category {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Engineering => "Engineering",
            Self::GameDesign => "Game Design",
            Self::Custom => "Custom",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Term {
    pub id: String,
    pub term: String,
    pub category: Category,
    pub source: String,
    pub meaning: String,
    #[serde(default)]
    pub replaces: Vec<String>,
    #[serde(default)]
    pub example_before: String,
    #[serde(default)]
    pub example_after: String,
    #[serde(default)]
    pub builtin: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VocabFile {
    pub version: u32,
    pub terms: Vec<Term>,
    #[serde(default)]
    pub accepted_count: u64,
}

impl Default for VocabFile {
    fn default() -> Self {
        Self {
            version: 1,
            terms: builtin::poteto_43(),
            accepted_count: 0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct VocabStore {
    path: PathBuf,
    data: VocabFile,
    persist: bool,
}

pub fn config_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("MEGACOOK_CONFIG_DIR")
        && !custom.trim().is_empty()
    {
        return PathBuf::from(custom);
    }
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("megacook")
}

pub fn default_vocab_path() -> PathBuf {
    config_dir().join("vocab.json")
}

pub fn slugify(term: &str) -> String {
    let mut out = String::with_capacity(term.len());
    let mut prev_dash = false;
    for ch in term.trim().to_lowercase().chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            prev_dash = false;
        } else if !prev_dash && !out.is_empty() {
            out.push('-');
            prev_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.is_empty() {
        "term".to_string()
    } else {
        out
    }
}

impl VocabStore {
    pub fn load_default() -> Self {
        Self::load_from(default_vocab_path())
    }

    /// Ephemeral in-memory store seeded with poteto's 43 terms. Never writes to disk.
    pub fn in_memory() -> Self {
        Self {
            path: PathBuf::from("<in-memory>"),
            data: VocabFile::default(),
            persist: false,
        }
    }

    pub fn load_from(path: PathBuf) -> Self {
        let data = if path.exists() {
            fs::read_to_string(&path)
                .ok()
                .and_then(|raw| serde_json::from_str::<VocabFile>(&raw).ok())
                .filter(|vf| !vf.terms.is_empty())
                .unwrap_or_default()
        } else {
            VocabFile::default()
        };
        Self { path, data, persist: true }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn terms(&self) -> &[Term] {
        &self.data.terms
    }

    pub fn accepted_count(&self) -> u64 {
        self.data.accepted_count
    }

    pub fn contains_term(&self, term: &str) -> bool {
        let needle = term.trim().to_lowercase();
        self.data
            .terms
            .iter()
            .any(|t| t.term.to_lowercase() == needle)
    }

    pub fn save(&self) -> std::io::Result<()> {
        if !self.persist {
            return Ok(());
        }
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = self.path.with_extension(format!(
            "json.{}.tmp",
            std::process::id()
        ));
        let json = serde_json::to_string_pretty(&self.data)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        fs::write(&tmp, format!("{json}\n"))?;
        fs::rename(&tmp, &self.path)?;
        Ok(())
    }

    pub fn add_or_update(&mut self, mut term: Term) -> std::io::Result<()> {
        if term.id.trim().is_empty() {
            term.id = slugify(&term.term);
        }
        let needle = term.term.trim().to_lowercase();
        if let Some(existing) = self
            .data
            .terms
            .iter_mut()
            .find(|t| t.id == term.id || t.term.to_lowercase() == needle)
        {
            *existing = term;
        } else {
            self.data.terms.push(term);
        }
        self.save()
    }

    pub fn add_from_ai(
        &mut self,
        term_name: &str,
        meaning: &str,
        vague_phrase: Option<&str>,
    ) -> std::io::Result<Term> {
        let replaces = vague_phrase
            .map(|p| p.trim().to_lowercase())
            .filter(|p| !p.is_empty())
            .into_iter()
            .collect();
        let entry = Term {
            id: slugify(term_name),
            term: term_name.trim().to_string(),
            category: Category::Custom,
            source: "ai-suggested".to_string(),
            meaning: meaning.trim().to_string(),
            replaces,
            example_before: String::new(),
            example_after: String::new(),
            builtin: false,
        };
        self.add_or_update(entry.clone())?;
        Ok(entry)
    }

    pub fn remove(&mut self, id_or_term: &str) -> std::io::Result<bool> {
        let needle = id_or_term.trim().to_lowercase();
        let before = self.data.terms.len();
        self.data
            .terms
            .retain(|t| t.id.to_lowercase() != needle && t.term.to_lowercase() != needle);
        let removed = self.data.terms.len() != before;
        if removed {
            self.save()?;
        }
        Ok(removed)
    }

    pub fn record_accepted(&mut self) {
        self.data.accepted_count = self.data.accepted_count.saturating_add(1);
        let _ = self.save();
    }

    pub fn reset_to_poteto_43(&mut self) -> std::io::Result<()> {
        self.data.terms = builtin::poteto_43();
        self.save()
    }

    pub fn filter(&self, query: &str, category: Option<&Category>) -> Vec<&Term> {
        let q = query.trim().to_lowercase();
        self.data
            .terms
            .iter()
            .filter(|t| category.is_none_or(|c| &t.category == c))
            .filter(|t| {
                q.is_empty()
                    || t.term.to_lowercase().contains(&q)
                    || t.meaning.to_lowercase().contains(&q)
                    || t.replaces.iter().any(|r| r.to_lowercase().contains(&q))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_have_exact_43_poteto_terms() {
        let terms = builtin::poteto_43();
        assert_eq!(terms.len(), 43);
        assert!(terms.iter().all(|t| t.source == "poteto-43"));
        assert!(terms.iter().any(|t| t.term == "megacook"));
        assert!(terms.iter().any(|t| t.term == "shift left"));
        assert!(terms.iter().any(|t| t.term == "invisible tutorial"));
    }

    #[test]
    fn add_persist_and_remove_custom_term() {
        let tmp = std::env::temp_dir().join(format!("megacook-vocab-test-{}.json", std::process::id()));
        let _ = fs::remove_file(&tmp);
        let mut store = VocabStore::load_from(tmp.clone());
        assert_eq!(store.terms().len(), 43);

        store
            .add_from_ai(
                "global illumination",
                "Indirect light bouncing between surfaces for realistic lighting.",
                Some("realistic bounced lighting"),
            )
            .unwrap();
        assert_eq!(store.terms().len(), 44);
        assert!(store.contains_term("global illumination"));

        let reloaded = VocabStore::load_from(tmp.clone());
        assert_eq!(reloaded.terms().len(), 44);
        assert!(reloaded.contains_term("Global Illumination"));

        let mut store2 = reloaded;
        assert!(store2.remove("global-illumination").unwrap());
        assert_eq!(store2.terms().len(), 43);
        let _ = fs::remove_file(&tmp);
    }
}
