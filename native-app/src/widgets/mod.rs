//! Components shared by pages and overlays.

pub mod button;
pub mod card;
pub mod controls;
pub mod crosshair_editor;
pub mod crosshair_preview;
pub mod feedback;
pub mod gs_kit;
pub mod keybinds_editor;
pub mod layout;
pub mod loadout;
pub mod match_row;
pub mod paint;
pub mod rank;
pub mod recent_list;
pub mod rr_chart;
pub mod search;
pub mod settings_editor;
pub mod sync_note;
pub mod teammates;

#[allow(unused_imports)]
pub use card::{Panel, card, stat_big, stat_small};
#[allow(unused_imports)]
pub use controls::{TextField, checkbox, checkbox_box, segmented, select, shadow_md, underline_tabs};
#[allow(unused_imports)]
pub use feedback::{BadgeKind, ErrorAction, Side, badge, dialog, empty, error_state, skeleton, skeleton_at, spinner, toast, tooltip};
#[allow(unused_imports)]
pub use layout::{Col, cell_text, cells, page, riot_id, virtual_rows};
#[allow(unused_imports)]
pub use rank::{paint_rank_icon, rank_badge, rank_icon, tier_name, tiers};
#[allow(unused_imports)]
pub use search::{RiotSearch, SearchStyle};
