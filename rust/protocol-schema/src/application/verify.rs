use std::collections::BTreeSet;
use std::path::PathBuf;

use crate::domain::error::SchemaError;
use crate::ports::{ArtifactStore, GeneratedArtifact};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VerifyIssueKind {
    Missing,
    ContentDrift,
    StaleExtraFile,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyIssue {
    pub path: PathBuf,
    pub kind: VerifyIssueKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyReport {
    pub checked_count: usize,
    pub issues: Vec<VerifyIssue>,
}

impl VerifyReport {
    pub fn is_clean(&self) -> bool {
        self.issues.is_empty()
    }
}

/// Compare regenerated artifacts byte-for-byte against the output store (with LF normalization).
pub fn verify_artifacts(
    artifacts: &[GeneratedArtifact],
    store: &dyn ArtifactStore,
    check_stale: bool,
) -> Result<VerifyReport, SchemaError> {
    let mut issues = Vec::new();
    let mut expected_paths = BTreeSet::new();

    for art in artifacts {
        expected_paths.insert(art.relative_path.clone());
        match store.read_existing(&art.relative_path)? {
            None => issues.push(VerifyIssue {
                path: art.relative_path.clone(),
                kind: VerifyIssueKind::Missing,
            }),
            Some(existing) => {
                let norm_existing = existing.replace("\r\n", "\n");
                let norm_expected = art.content.replace("\r\n", "\n");
                if norm_existing != norm_expected {
                    issues.push(VerifyIssue {
                        path: art.relative_path.clone(),
                        kind: VerifyIssueKind::ContentDrift,
                    });
                }
            }
        }
    }

    if check_stale {
        for existing_path in store.list_existing_files()? {
            if !expected_paths.contains(&existing_path) {
                issues.push(VerifyIssue {
                    path: existing_path,
                    kind: VerifyIssueKind::StaleExtraFile,
                });
            }
        }
    }

    Ok(VerifyReport {
        checked_count: artifacts.len(),
        issues,
    })
}
