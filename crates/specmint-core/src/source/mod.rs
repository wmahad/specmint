mod cache;
mod fetch;
mod git;

use std::path::{Path, PathBuf};
use std::time::Duration;

use sha2::{Digest, Sha256};
use tracing::{debug, info};

use crate::config::CacheConfig;
use crate::error::{Error, Result};
use crate::input::{GitInput, Input};

pub use cache::{CacheMeta, SchemaCache};

#[derive(Debug, Clone)]
pub struct LoadedSchema {
    pub bytes: Vec<u8>,
    pub content_hash: String,
    pub etag: Option<String>,
    pub from_cache: bool,
}

pub(crate) fn hex_encode(bytes: impl AsRef<[u8]>) -> String {
    hex::encode(bytes.as_ref())
}

impl LoadedSchema {
    fn local(bytes: Vec<u8>) -> Self {
        Self {
            content_hash: Self::hash_bytes(&bytes),
            bytes,
            etag: None,
            from_cache: false,
        }
    }

    pub fn hash_bytes(bytes: &[u8]) -> String {
        let mut hasher = Sha256::new();
        hasher.update(bytes);
        hex_encode(hasher.finalize())
    }
}

pub struct SourceLoader {
    cache: SchemaCache,
    use_etag: bool,
    use_content_hash: bool,
}

impl SourceLoader {
    pub fn new(cache_cfg: &CacheConfig) -> Result<Self> {
        Ok(Self {
            cache: SchemaCache::open(&cache_cfg.dir)?,
            use_etag: cache_cfg.use_etag,
            use_content_hash: cache_cfg.use_content_hash,
        })
    }

    pub fn load(&self, input: &Input, force: bool) -> Result<LoadedSchema> {
        match input {
            Input::Path(path) => self.load_path(path),
            Input::Url(url) => self.load_url(url, force),
            Input::Git(git) => self.load_git(git, force),
            Input::Inline(text) => Ok(LoadedSchema::local(text.as_bytes().to_vec())),
            Input::Object(spec) => Ok(LoadedSchema::local(serde_json::to_vec(spec)?)),
        }
    }

    fn load_path(&self, path: &Path) -> Result<LoadedSchema> {
        let bytes = std::fs::read(path)
            .map_err(|e| Error::source(format!("failed to read {}: {e}", path.display())))?;
        Ok(LoadedSchema::local(bytes))
    }

    fn load_git(&self, input: &GitInput, force: bool) -> Result<LoadedSchema> {
        let key = git::cache_key(input);
        let cache = SchemaCache::open(&self.cache.dir().join("git").join(&key))?;
        if !force
            && self.use_content_hash
            && let Some(cached) = cache.read_if_fresh()?
        {
            let cached_commit = cached.meta.etag.as_deref();
            let unchanged = input.pins_a_commit()
                || !self.use_etag
                || (cached_commit.is_some()
                    && git::remote_commit(input)?.as_deref() == cached_commit);
            if unchanged {
                info!(input = %input, "git spec unchanged; using cache");
                return Ok(LoadedSchema {
                    bytes: cached.bytes,
                    content_hash: cached.meta.content_hash,
                    etag: cached.meta.etag,
                    from_cache: true,
                });
            }
        }
        debug!(input = %input, "fetching git spec");
        let work_dir = self.cache.dir().join("git").join(format!("{key}.fetch"));
        let fetched = git::fetch(input, &work_dir)?;
        let content_hash = LoadedSchema::hash_bytes(&fetched.bytes);
        let commit_etag = fetched.commit;
        cache.write(&fetched.bytes, &content_hash, Some(&commit_etag))?;
        Ok(LoadedSchema {
            bytes: fetched.bytes,
            content_hash,
            etag: Some(commit_etag),
            from_cache: false,
        })
    }

    fn load_url(&self, url: &str, force: bool) -> Result<LoadedSchema> {
        let auth = std::env::var("SPECMINT_BASIC_AUTH")
            .ok()
            .filter(|s| !s.is_empty());
        if auth.is_none() {
            tracing::warn!(
                %url,
                "SPECMINT_BASIC_AUTH unset; fetching without Authorization (401/403 likely)"
            );
        }

        if !force
            && self.use_content_hash
            && let Some(cached) = self.cache.read_if_fresh()?
        {
            if self.use_etag {
                match fetch::conditional_get(url, auth.as_deref(), cached.meta.etag.as_deref())? {
                    fetch::FetchOutcome::NotModified => {
                        info!("schema unchanged (HTTP 304); using cache");
                        return Ok(LoadedSchema {
                            bytes: cached.bytes,
                            content_hash: cached.meta.content_hash,
                            etag: cached.meta.etag,
                            from_cache: true,
                        });
                    }
                    fetch::FetchOutcome::Body { bytes, etag } => {
                        return self.store_and_return(bytes, etag);
                    }
                }
            } else {
                debug!("using content-hash cache without revalidation");
                return Ok(LoadedSchema {
                    bytes: cached.bytes,
                    content_hash: cached.meta.content_hash,
                    etag: cached.meta.etag,
                    from_cache: true,
                });
            }
        }

        let outcome = fetch::conditional_get(url, auth.as_deref(), None)?;
        match outcome {
            fetch::FetchOutcome::NotModified => unreachable!("no etag sent"),
            fetch::FetchOutcome::Body { bytes, etag } => self.store_and_return(bytes, etag),
        }
    }

    fn store_and_return(&self, bytes: Vec<u8>, etag: Option<String>) -> Result<LoadedSchema> {
        let content_hash = LoadedSchema::hash_bytes(&bytes);
        self.cache.write(&bytes, &content_hash, etag.as_deref())?;
        Ok(LoadedSchema {
            bytes,
            content_hash,
            etag,
            from_cache: false,
        })
    }
}

pub fn resolve_basic_auth_header(user_pass: &str) -> String {
    use base64::Engine;
    let encoded = base64::engine::general_purpose::STANDARD.encode(user_pass.as_bytes());
    format!("Basic {encoded}")
}

pub fn http_client() -> Result<reqwest::blocking::Client> {
    reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(120))
        .user_agent(concat!("specmint/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(Error::from)
}

#[derive(Debug, Clone)]
pub struct CachedBundle {
    pub bytes: Vec<u8>,
    pub meta: CacheMeta,
}

#[derive(Debug, Clone)]
pub struct GenerateFingerprint {
    pub path: PathBuf,
}

impl GenerateFingerprint {
    pub fn in_cache_dir(cache_dir: &Path) -> Self {
        Self {
            path: cache_dir.join("last-generate.json"),
        }
    }

    pub fn for_config(cache_dir: &Path, name: Option<&str>) -> Self {
        match name {
            None => Self::in_cache_dir(cache_dir),
            Some(name) => {
                let key = hex_encode(Sha256::digest(name.as_bytes()));
                Self {
                    path: cache_dir.join(format!("last-generate.{}.json", &key[..16])),
                }
            }
        }
    }

    pub fn read_hash(&self) -> Result<Option<String>> {
        if !self.path.exists() {
            return Ok(None);
        }
        let raw = std::fs::read_to_string(&self.path)?;
        let value: serde_json::Value = serde_json::from_str(&raw)?;
        Ok(value
            .get("hash")
            .and_then(|v| v.as_str())
            .map(str::to_owned))
    }

    pub fn write_hash(&self, hash: &str) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let body = serde_json::json!({
            "hash": hash,
            "written_at": chrono_timestamp(),
        });
        std::fs::write(&self.path, serde_json::to_vec_pretty(&body)?)?;
        Ok(())
    }
}

fn chrono_timestamp() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    secs.to_string()
}
