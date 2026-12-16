//! 仅用文件 SHA-1 关联跨平台发布的同一份文件。保留原始 CF 文件名、ID 和校验值。

use super::CfFile;
use crate::errors::LauncherError;
use crate::models::modpack::{ModrinthFile, ModrinthModpackVersion};
use crate::services::modrinth::ModrinthService;
use log::{info, warn};
use std::collections::HashMap;
use std::time::Duration;

const BATCH_SIZE: usize = 100;
// 可选数据源不可达时限制整轮查询的等待时间，保留前面已经命中的文件。
const LOOKUP_BUDGET: Duration = Duration::from_secs(12);

pub(crate) async fn match_modrinth_files(
    files: &[CfFile],
    service: &ModrinthService,
) -> HashMap<String, ModrinthFile> {
    lookup(files, |hashes| service.get_versions_by_hashes(hashes)).await
}

async fn lookup<F, Fut>(files: &[CfFile], mut query: F) -> HashMap<String, ModrinthFile>
where
    F: FnMut(Vec<String>) -> Fut,
    Fut: Future<Output = Result<HashMap<String, ModrinthModpackVersion>, LauncherError>>,
{
    let mut hashes: Vec<_> = files
        .iter()
        .map(|file| file.sha1.as_str())
        .filter(|hash| hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(str::to_ascii_lowercase)
        .collect();
    hashes.sort_unstable();
    hashes.dedup();

    let mut matches = HashMap::new();
    let deadline = tokio::time::Instant::now() + LOOKUP_BUDGET;
    for batch in hashes.chunks(BATCH_SIZE) {
        let mut versions = match tokio::time::timeout_at(deadline, query(batch.to_vec())).await {
            Ok(Ok(versions)) => versions,
            Ok(Err(err)) => {
                warn!("Modrinth 哈希查询失败，保留原下载方式: {}", err);
                continue;
            }
            Err(_) => {
                warn!("Modrinth 哈希查询超时，剩余文件保留原下载方式");
                break;
            }
        };
        for hash in batch {
            let Some(version) = versions.remove(hash) else {
                continue;
            };
            // 一个版本可能同时包含多个加载器的文件，不能用 primary 兜底。
            if let Some(file) = version.files.into_iter().find(|file| {
                file.hashes.sha1.eq_ignore_ascii_case(hash)
                    && file.url.starts_with("https://cdn.modrinth.com/")
            }) {
                matches.insert(hash.clone(), file);
            }
        }
    }
    info!(
        "Modrinth 匹配到 {}/{} 个 CurseForge 文件哈希",
        matches.len(),
        hashes.len()
    );
    matches
}

impl CfFile {
    pub(crate) fn download_urls(&self, matches: &HashMap<String, ModrinthFile>) -> Vec<String> {
        let mut urls = Vec::new();
        if let Some(file) = matches.get(&self.sha1.to_ascii_lowercase())
            && (self.file_length == 0 || file.size == 0 || self.file_length == file.size)
        {
            urls.push(file.url.clone());
        }
        let original = self.download_url.trim();
        if !original.is_empty() && !urls.iter().any(|url| url == original) {
            urls.push(original.to_string());
        }
        urls
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::modpack::ModrinthHashes;
    use crate::services::curseforge::CurseForgeService;
    use std::future::ready;

    const SHA1: &str = "945428f87f5eef82e85cb548193d2041cad1c411";
    const ORIGINAL: &str = "https://mediafilez.forgecdn.net/files/9882/491/jei.jar";
    const MATCH: &str = "https://cdn.modrinth.com/data/u6dRKJwZ/versions/XgC44Ayp/jei.jar";

    fn cf_file(sha1: &str) -> CfFile {
        CfFile {
            id: 9882491,
            project_id: 238222,
            sha1: sha1.to_string(),
            file_name: "original.jar".into(),
            file_length: 42,
            download_url: ORIGINAL.into(),
            ..Default::default()
        }
    }

    fn version(hash: &str, url: &str) -> ModrinthModpackVersion {
        let mut version = CurseForgeService::file_to_modrinth_version(&cf_file(&"0".repeat(40)));
        version.files[0].url = "https://cdn.modrinth.com/primary.jar".into();
        version.files.push(ModrinthFile {
            filename: "alternate.jar".into(),
            url: url.into(),
            size: 42,
            primary: false,
            hashes: ModrinthHashes {
                sha1: hash.into(),
                sha512: String::new(),
            },
        });
        version
    }

    #[tokio::test]
    async fn deduplicates_and_selects_only_the_matching_file() {
        let original = cf_file(SHA1);
        let mut no_url = cf_file(&SHA1.to_uppercase());
        no_url.download_url.clear();
        let matches = lookup(
            &[
                original.clone(),
                no_url.clone(),
                cf_file(""),
                cf_file("bad"),
            ],
            |hashes| {
                assert_eq!(hashes, [SHA1]);
                ready(Ok(HashMap::from([(
                    SHA1.to_string(),
                    version(&SHA1.to_uppercase(), MATCH),
                )])))
            },
        )
        .await;
        assert_eq!(original.download_urls(&matches), [MATCH, ORIGINAL]);
        assert_eq!(no_url.download_urls(&matches), [MATCH]);
        no_url.file_length += 1;
        assert!(no_url.download_urls(&matches).is_empty());
    }

    #[tokio::test]
    async fn ignores_wrong_hash_untrusted_url_and_missing_version() {
        let mut file = cf_file(SHA1);
        for result in [
            Some(version(&"b".repeat(40), MATCH)),
            Some(version(
                SHA1,
                "https://cdn.modrinth.com.example.org/test.jar",
            )),
            None,
        ] {
            let matches = lookup(std::slice::from_ref(&file), |_| {
                ready(Ok(result
                    .clone()
                    .into_iter()
                    .map(|v| (SHA1.into(), v))
                    .collect()))
            })
            .await;
            assert!(matches.is_empty());
            assert_eq!(file.download_urls(&matches), [ORIGINAL]);
        }
        file.download_url.clear();
        assert!(file.download_urls(&HashMap::new()).is_empty());
    }

    #[tokio::test]
    async fn failed_batch_does_not_discard_other_results() {
        let files: Vec<_> = (1..=BATCH_SIZE + 1)
            .map(|n| cf_file(&format!("{n:040x}")))
            .collect();
        let mut calls = 0;
        let matches = lookup(&files, |batch| {
            calls += 1;
            if calls == 1 {
                assert_eq!(batch.len(), BATCH_SIZE);
                return ready(Err(LauncherError::Custom("offline".into())));
            }
            assert_eq!(batch.len(), 1);
            ready(Ok(HashMap::from([(
                batch[0].clone(),
                version(&batch[0], MATCH),
            )])))
        })
        .await;
        assert_eq!(calls, 2);
        assert_eq!(files[0].download_urls(&matches), [ORIGINAL]);
        assert_eq!(files[BATCH_SIZE].download_urls(&matches), [MATCH, ORIGINAL]);
    }

    #[tokio::test]
    #[ignore = "需联网访问麦块、Modrinth 和 CFWidget，并依赖公开项目的版本列表"]
    async fn live_jei_hash_lookup() {
        let reference = super::super::CfManifestRef {
            project_id: 238222,
            file_id: 9882491,
        };
        let files = CurseForgeService::new()
            .resolve_manifest_files(&[reference, reference], "1.20.1", |_, _| {})
            .await
            .unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].sha1, SHA1);
        let matches = match_modrinth_files(&files, &ModrinthService::new()).await;
        let urls = files[0].download_urls(&matches);
        assert!(urls[0].starts_with("https://cdn.modrinth.com/"));
        let manual = super::super::manual_files(files).await.unwrap();
        assert!(manual[0].url.ends_with("/mc-mods/jei/files/9882491"));
    }

    #[tokio::test]
    async fn skips_query_when_no_valid_hashes() {
        let matches = lookup(&[cf_file(""), cf_file(&"z".repeat(40))], |_| async {
            panic!("should not query Modrinth")
        })
        .await;
        assert!(matches.is_empty());
    }
}
