pub mod ir;
pub mod lowering;
pub mod source_map;

pub use lowering::{
    lower_visual_project_json,
    LoweredVisualProject,
};