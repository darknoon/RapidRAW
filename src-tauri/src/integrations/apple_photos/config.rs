use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct ApplePhotosSettings {
    pub enabled: bool,
    pub cache_limit_gb: u32,
    pub prefer_raw: bool,
}

impl Default for ApplePhotosSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            cache_limit_gb: 20,
            prefer_raw: true,
        }
    }
}
