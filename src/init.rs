use std::fs;

use anyhow::{Context, Result};

use crate::config;

const TEMPLATE: &str = include_str!("../dnstry.example.toml");

pub fn run() -> Result<()> {
    let path = config::default_path()?;

    if path.exists() {
        println!("Config already exists: {}", path.display());
        return Ok(());
    }

    fs::write(&path, TEMPLATE).with_context(|| {
        format!(
            "cannot write {}; place the config there manually or pass an explicit path",
            path.display()
        )
    })?;

    println!("Created {}", path.display());
    Ok(())
}
