//! Zip files: what is inside one, and taking the files out.

use std::io::{self, Read, Seek};

#[derive(Debug)]
pub enum ZipError {
    Damaged,
    Climbs,
    TooMany,
    TooDeep,
    Password,
    Packing,
    Nothing { links: u32, special: u32 },
    NoRoom { needed: u64, free: u64 },
    TooTight { needed: u64 },
    Stopped,
    Io(io::Error),
}

impl ZipError {
    pub fn words(&self) -> Option<String> {
        Some("This zip is damaged, so nothing was extracted.".into())
    }
}

#[derive(Debug)]
pub struct Plan;

impl Plan {
    pub fn files(&self) -> u32 {
        0
    }
    pub fn folders(&self) -> u32 {
        0
    }
    pub fn size(&self) -> u64 {
        0
    }
    pub fn folder_name(&self) -> &str {
        ""
    }
    pub fn first_names(&self, _most: usize) -> Vec<String> {
        Vec::new()
    }
    pub fn left_out(&self) -> Option<String> {
        None
    }
}

pub fn look<R: Read + Seek>(_: &mut R, _: &str, _: &dyn Fn() -> bool) -> Result<Plan, ZipError> {
    Err(ZipError::Damaged)
}

pub fn stem(name: &str) -> &str {
    name
}

pub fn size_words(_: u64) -> String {
    String::new()
}
