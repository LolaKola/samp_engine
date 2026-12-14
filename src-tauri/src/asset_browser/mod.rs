//! Asset Browser backend.

pub mod scanner;

pub use scanner::{
    scan_gta_assets_with_sources,
    scan_gta_assets_with_sources_and_cancel,
    scan_gta_assets_with_callbacks_and_cancel,
    AssetCatalog,
};
