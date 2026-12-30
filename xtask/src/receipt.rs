use crate::cli::Mode;
use crate::git::is_hex_sha40;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

pub(crate) const RECEIPT_FILE: &str = "verify-receipt.json";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WorktreeState {
    Clean,
    Dirty,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Status {
    Passed,
    Failed,
    Incomplete,
}

impl Status {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Passed => "PASSED",
            Self::Failed => "FAILED",
            Self::Incomplete => "INCOMPLETE",
        }
    }

    pub(crate) fn exit_code(self) -> u8 {
        match self {
            Self::Passed => 0,
            Self::Failed => 1,
            Self::Incomplete => 3,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Receipt {
    pub base_sha: String,
    pub head_sha: String,
    pub mode: String,
    pub status: String,
}

pub(crate) fn receipt_path(git_dir: &Path) -> PathBuf {
    git_dir.join(RECEIPT_FILE)
}

pub(crate) fn write_receipt(git_dir: &Path, receipt: &Receipt) -> Result<(), String> {
    let mut encoded = serde_json::to_vec_pretty(receipt)
        .map_err(|err| format!("failed to encode receipt JSON: {err}"))?;
    encoded.push(b'\n');
    let target = receipt_path(git_dir);
    let tmp = git_dir.join(format!("{RECEIPT_FILE}.tmp.{}", std::process::id()));
    fs::write(&tmp, encoded).map_err(|err| format!("failed to write {}: {err}", tmp.display()))?;
    fs::rename(&tmp, &target).map_err(|err| {
        let _ = fs::remove_file(&tmp);
        format!("failed to replace {}: {err}", target.display())
    })
}

pub(crate) fn verify_receipt(
    git_dir: &Path,
    worktree: WorktreeState,
    expected_base: &str,
    expected_head: &str,
    expected_mode: Option<Mode>,
) -> Result<Receipt, String> {
    if worktree != WorktreeState::Clean {
        return Err("working tree is dirty; receipt check requires a clean tree".to_string());
    }
    if !is_hex_sha40(expected_base) || !is_hex_sha40(expected_head) {
        return Err("expected base and HEAD must be 40-hex lowercase SHAs".to_string());
    }
    let path = receipt_path(git_dir);
    let raw = fs::read_to_string(&path)
        .map_err(|err| format!("cannot read {}: {err}", path.display()))?;
    let value: serde_json::Value =
        serde_json::from_str(&raw).map_err(|err| format!("invalid receipt JSON: {err}"))?;
    let obj = value
        .as_object()
        .ok_or_else(|| "receipt JSON must be an object".to_string())?;
    let receipt = Receipt {
        base_sha: required_string(obj, "base_sha")?,
        head_sha: required_string(obj, "head_sha")?,
        mode: required_string(obj, "mode")?,
        status: required_string(obj, "status")?,
    };
    validate_receipt_fields(&receipt, expected_base, expected_head, expected_mode)?;
    Ok(receipt)
}

fn required_string(
    obj: &serde_json::Map<String, serde_json::Value>,
    key: &str,
) -> Result<String, String> {
    obj.get(key)
        .and_then(serde_json::Value::as_str)
        .map(ToOwned::to_owned)
        .ok_or_else(|| format!("receipt is missing string field '{key}'"))
}

fn validate_receipt_fields(
    receipt: &Receipt,
    expected_base: &str,
    expected_head: &str,
    expected_mode: Option<Mode>,
) -> Result<(), String> {
    if !is_hex_sha40(&receipt.base_sha) {
        return Err(format!(
            "receipt base_sha is not a 40-hex SHA: {}",
            receipt.base_sha
        ));
    }
    if !is_hex_sha40(&receipt.head_sha) {
        return Err(format!(
            "receipt head_sha is not a 40-hex SHA: {}",
            receipt.head_sha
        ));
    }
    let parsed_mode: Mode = receipt.mode.parse()?;
    if !parsed_mode.writes_receipt() {
        return Err(format!(
            "receipt mode must be review or ci, got {}",
            receipt.mode
        ));
    }
    if let Some(want) = expected_mode
        && parsed_mode != want
    {
        return Err(format!(
            "receipt mode {} does not match expected {want}",
            receipt.mode
        ));
    }
    if receipt.status != Status::Passed.as_str() {
        return Err(format!(
            "receipt status is {}, expected PASSED",
            receipt.status
        ));
    }
    if receipt.head_sha != expected_head {
        return Err(format!(
            "receipt head_sha {} does not match HEAD {expected_head}",
            receipt.head_sha
        ));
    }
    if receipt.base_sha != expected_base {
        return Err(format!(
            "receipt base_sha {} does not match merge-base {expected_base}",
            receipt.base_sha
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn sha(byte: char) -> String {
        std::iter::repeat_n(byte, 40).collect()
    }

    fn sample(base: &str, head: &str, mode: &str, status: &str) -> Receipt {
        Receipt {
            base_sha: base.to_string(),
            head_sha: head.to_string(),
            mode: mode.to_string(),
            status: status.to_string(),
        }
    }

    #[test]
    fn writes_verifies_and_overwrites_stale_passed_receipts() {
        let dir = TempDir::new().unwrap();
        let (base, head) = (sha('a'), sha('b'));
        let passed = sample(&base, &head, "review", "PASSED");
        write_receipt(dir.path(), &passed).unwrap();
        assert_eq!(
            verify_receipt(
                dir.path(),
                WorktreeState::Clean,
                &base,
                &head,
                Some(Mode::Review)
            ),
            Ok(passed)
        );
        assert_eq!(
            verify_receipt(dir.path(), WorktreeState::Clean, &base, &head, None)
                .unwrap()
                .mode,
            "review"
        );

        for status in [Status::Failed, Status::Incomplete] {
            write_receipt(dir.path(), &sample(&base, &head, "review", status.as_str())).unwrap();
            let err =
                verify_receipt(dir.path(), WorktreeState::Clean, &base, &head, None).unwrap_err();
            assert!(err.contains(status.as_str()), "unexpected error: {err}");
        }
    }

    #[test]
    fn rejects_dirty_mismatched_and_malformed_receipts() {
        let dir = TempDir::new().unwrap();
        let (base, head, other) = (sha('1'), sha('2'), sha('3'));
        write_receipt(dir.path(), &sample(&base, &head, "review", "PASSED")).unwrap();

        assert!(verify_receipt(dir.path(), WorktreeState::Dirty, &base, &head, None).is_err());
        assert!(verify_receipt(dir.path(), WorktreeState::Clean, &base, &other, None).is_err());
        assert!(verify_receipt(dir.path(), WorktreeState::Clean, &other, &head, None).is_err());
        assert!(
            verify_receipt(
                dir.path(),
                WorktreeState::Clean,
                &base,
                &head,
                Some(Mode::Ci)
            )
            .is_err()
        );
        assert!(verify_receipt(dir.path(), WorktreeState::Clean, "short", &head, None).is_err());

        for bad_json in [
            "[]",
            "\"text\"",
            "null",
            "123",
            "{}",
            r#"{"base_sha":"abc","head_sha":"def","mode":"review","status":"PASSED"}"#,
        ] {
            fs::write(receipt_path(dir.path()), bad_json).unwrap();
            assert!(
                verify_receipt(dir.path(), WorktreeState::Clean, &base, &head, None).is_err(),
                "expected rejection for {bad_json}"
            );
        }

        let upper = sha('A');
        write_receipt(dir.path(), &sample(&upper, &head, "ci", "PASSED")).unwrap();
        assert!(verify_receipt(dir.path(), WorktreeState::Clean, &upper, &head, None).is_err());

        write_receipt(dir.path(), &sample(&base, &head, "fast", "PASSED")).unwrap();
        assert!(verify_receipt(dir.path(), WorktreeState::Clean, &base, &head, None).is_err());
    }
}
