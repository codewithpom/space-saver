//! Stand-ins so each part can be built and tested before the others exist. Nothing here touches the disk.

use crate::*;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// 2027-01-01.
pub const NOW: Timestamp = 1_798_761_600;
pub const MB: u64 = 1024 * 1024;

/// A small developer drive rooted at `C:\`, as scan events.
pub fn fake_scan() -> Vec<ScanEvent> {
    let mut b = ScanBatch::default();
    let old = NOW - 400 * DAY;
    let recent = NOW - 2 * DAY;
    let d = flags::DIR;
    let rows: &[(u32, u32, &str, u16, u64, Timestamp)] = &[
        (0, 0, "C:\\", d, 0, recent),
        (1, 0, "Users", d, 0, recent),
        (2, 1, "dev", d, 0, recent),
        (3, 2, "old-app", d, 0, recent),
        (4, 3, "package.json", 0, 1, old),
        (5, 3, "node_modules", d, 0, recent),
        (6, 5, "react.js", 0, 300 * MB, old),
        (7, 5, "vite.js", 0, 100 * MB, old),
        (8, 2, "video.mp4", 0, 900 * MB, recent),
        (9, 2, "link-to-d", d | flags::LINK, 0, recent),
        (10, 2, "cloud.zip", flags::CLOUD, 0, old),
        (11, 1, "other", d, 0, recent),
        (12, 11, "secret-plan.docx", 0, 50 * MB, recent),
        (13, 0, "Windows", d | flags::SYSTEM, 0, recent),
        (14, 13, "system.dll", flags::SYSTEM | flags::HARD_LINK, 200 * MB, old),
    ];
    for &(id, parent, name, flags, allocated, modified) in rows {
        let logical = if name == "cloud.zip" { 700 * MB } else { allocated };
        b.push(name, WireEntry { id, parent, name_off: 0, name_len: 0, flags, logical, allocated, modified });
    }
    vec![
        ScanEvent::Started { root: "C:\\".into(), method: ScanMethod::Mft },
        ScanEvent::Batch(b),
        ScanEvent::Finished { files: 7, errors: 0, at: NOW },
    ]
}

#[derive(Default)]
pub struct FakeHistory(pub Mutex<Vec<HistoryEntry>>);
impl HistorySink for FakeHistory {
    fn record(&self, entry: &HistoryEntry) -> AppResult<()> {
        self.0.lock().unwrap().push(entry.clone());
        Ok(())
    }
}

/// Records calls and removes nothing.
#[derive(Default)]
pub struct FakeRemover {
    pub recycled: Mutex<Vec<PathBuf>>,
    pub removed: Mutex<Vec<PathBuf>>,
    pub purged: Mutex<Vec<PathBuf>>,
    pub fail_on: Mutex<Vec<PathBuf>>,
}
impl FakeRemover {
    fn act(&self, log: &Mutex<Vec<PathBuf>>, path: &Path) -> AppResult<()> {
        if self.fail_on.lock().unwrap().iter().any(|p| p == path) {
            return Err(AppError::Other("fake failure".into()));
        }
        log.lock().unwrap().push(path.into());
        Ok(())
    }
}
impl Remover for FakeRemover {
    fn recycle(&self, path: &Path) -> AppResult<()> {
        self.act(&self.recycled, path)
    }
    fn remove_for_good(&self, path: &Path) -> AppResult<()> {
        self.act(&self.removed, path)
    }
    fn purge_recycled(&self, original: &Path) -> AppResult<()> {
        self.act(&self.purged, original)
    }
}

/// Free space rises by 10 MB on every call.
#[derive(Default)]
pub struct FakeSystem {
    pub calls: Mutex<u64>,
    pub running: Vec<String>,
    pub in_use: Vec<PathBuf>,
    pub installed: Vec<String>,
    pub commands: Mutex<Vec<Vec<String>>>,
}
impl SystemProbe for FakeSystem {
    fn free_space(&self, _: &Path) -> AppResult<u64> {
        let mut n = self.calls.lock().unwrap();
        *n += 1;
        Ok(1000 * MB + *n * 10 * MB)
    }
    fn used_by(&self, path: &Path) -> Vec<String> {
        if self.in_use.iter().any(|p| p == path) { vec!["Fake Editor".into()] } else { vec![] }
    }
    fn is_running(&self, executable: &str) -> bool {
        self.running.iter().any(|r| r.eq_ignore_ascii_case(executable))
    }
    fn run(&self, program: &str, args: &[String]) -> Option<AppResult<()>> {
        if !self.installed.iter().any(|p| p == program) {
            return None;
        }
        let mut call = vec![program.to_string()];
        call.extend_from_slice(args);
        self.commands.lock().unwrap().push(call);
        Some(Ok(()))
    }
    fn now(&self) -> Timestamp {
        NOW
    }
}

/// Fixed answers for the MCP tests.
#[derive(Default)]
pub struct FakeBackend {
    pub proposals: Mutex<Vec<ProposedItem>>,
    pub cleaned: Mutex<Vec<String>>,
}
pub fn row(path: &str, allocated: u64) -> ItemRow {
    ItemRow {
        path: path.into(), is_dir: true, allocated, logical: allocated, items: 2, last_changed: Some(NOW - 400 * DAY),
        is_link: false, is_hard_linked: false, is_cloud_only: false,
    }
}
impl AppBackend for FakeBackend {
    fn disk_overview(&self) -> AppResult<Overview> {
        Ok(Overview {
            drives: vec![DriveInfo { drive: "C:".into(), file_system: "NTFS".into(), total: 1000 * MB, free: 100 * MB }],
            scanned_at: Some(NOW),
            reclaimable: 400 * MB,
        })
    }
    fn top_items(&self, _: ItemQuery) -> AppResult<Page> {
        Ok(Page { rows: vec![row("C:\\Users\\dev", 1300 * MB)], total_matches: 1, next_cursor: None, scanned_at: Some(NOW) })
    }
    fn search(&self, q: ItemQuery) -> AppResult<Page> {
        self.top_items(q)
    }
    fn explain_path(&self, path: &str) -> AppResult<Explanation> {
        if path.starts_with("C:\\missing") {
            return Err(AppError::NotFound(path.into()));
        }
        Ok(Explanation { item: row(path, MB), tier: Tier::Review, reason: "No recipe matches.".into(), recipe_id: None })
    }
    fn find_junk(&self) -> AppResult<Vec<Finding>> {
        Ok(vec![])
    }
    fn what_grew(&self, drive: &str, _: u32, _: usize) -> AppResult<GrowthReport> {
        let s = |id, used| SnapshotInfo { id, drive: drive.into(), taken_at: NOW, used };
        Ok(GrowthReport { from: s(1, 1), to: s(2, 2), rows: vec![] })
    }
    fn propose_cleanup(&self, items: Vec<ProposedItem>) -> AppResult<ProposalResult> {
        self.proposals.lock().unwrap().extend(items);
        Ok(ProposalResult { added: vec![], refused: vec![] })
    }
    fn clean_safe(&self, ids: Vec<String>) -> AppResult<CleanupReport> {
        self.cleaned.lock().unwrap().extend(ids);
        Ok(CleanupReport { outcomes: vec![], free_before: 1, free_after: 1 + 5 * MB, waiting_in_bin: 0 })
    }
    fn cleanup_status(&self) -> AppResult<Vec<CartItem>> {
        Ok(vec![])
    }
}
