use crate::*;
use serde::{Deserialize, Serialize};
use std::io::{self, Read, Write};

/// Same meaning as mathom's `EntryFlags` bits.
pub mod flags {
    pub const DIR: u16 = 1 << 0;
    pub const LINK: u16 = 1 << 1;
    pub const ERROR: u16 = 1 << 2;
    pub const COMPRESSED: u16 = 1 << 3;
    pub const SPARSE: u16 = 1 << 4;
    pub const CLOUD: u16 = 1 << 5;
    pub const HARD_LINK: u16 = 1 << 6;
    pub const SYSTEM: u16 = 1 << 7;
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WireEntry {
    /// Root is 0 and is its own parent. Parents always arrive before children.
    pub id: u32,
    pub parent: u32,
    pub name_off: u32,
    pub name_len: u16,
    pub flags: u16,
    pub logical: u64,
    pub allocated: u64,
    pub modified: Timestamp,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ScanBatch {
    pub names: String,
    pub entries: Vec<WireEntry>,
}
impl ScanBatch {
    pub fn push(&mut self, name: &str, mut entry: WireEntry) {
        entry.name_off = self.names.len() as u32;
        entry.name_len = name.len() as u16;
        self.names.push_str(name);
        self.entries.push(entry);
    }
    pub fn name(&self, entry: &WireEntry) -> Option<&str> {
        let start = entry.name_off as usize;
        self.names.get(start..start + entry.name_len as usize)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScanMethod {
    Mft,
    FolderWalk,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ScanEvent {
    Started { root: String, method: ScanMethod },
    Batch(ScanBatch),
    Progress { files: u64, bytes: u64 },
    Finished { files: u64, errors: u64, at: Timestamp },
    Failed { message: String },
    /// Something directly inside these folders changed. Sent while watching.
    FoldersChanged { paths: Vec<String> },
    /// The change journal lost track. A new scan is needed.
    WatchLost { message: String },
}

/// The admin helper accepts only these. None of them can change the disk.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum HelperRequest {
    Ping,
    Scan { root: String },
    Watch { drive: String },
    Stop,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum HelperReply {
    Pong { version: String, elevated: bool },
    Event(ScanEvent),
}

/// MCP bridge to app. One JSON object per line each way.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "method", content = "params", rename_all = "snake_case")]
pub enum AppRequest {
    DiskOverview,
    TopItems(ItemQuery),
    Search(ItemQuery),
    ExplainPath { path: String },
    FindJunk,
    WhatGrew { drive: String, since_days: u32, limit: usize },
    ProposeCleanup { items: Vec<ProposedItem> },
    CleanSafe { recipe_ids: Vec<String> },
    CleanupStatus,
}

/// Largest frame either side accepts, so a bad length can't exhaust memory.
pub const MAX_FRAME: usize = 64 * 1024 * 1024;

/// Length-prefixed postcard frame, used between app and admin helper.
pub fn write_frame<T: Serialize>(w: &mut impl Write, value: &T) -> io::Result<()> {
    let bytes = postcard::to_stdvec(value).map_err(io::Error::other)?;
    if bytes.len() > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "frame too large"));
    }
    w.write_all(&(bytes.len() as u32).to_le_bytes())?;
    w.write_all(&bytes)?;
    w.flush()
}

pub fn read_frame<T: for<'de> Deserialize<'de>>(r: &mut impl Read) -> io::Result<T> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len)?;
    let len = u32::from_le_bytes(len) as usize;
    if len > MAX_FRAME {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "frame too large"));
    }
    let mut bytes = vec![0; len];
    r.read_exact(&mut bytes)?;
    postcard::from_bytes(&bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}
