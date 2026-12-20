//! Trace names that mark row families in a rendered frame, so a frame's rows can be read back by
//! family: each family keeps two heights and one title column. The rendered lint that checked them
//! (DESIGN-v3 §9.4) isn't run in the prototype phase; the names stay on the rows.

/// Every thread row in the sidebar.
pub const ROW_TRACE: &str = "sidebar-row";

/// Filtered and cross-project rows lead with a status lamp and carry the machine below the title.
pub const LOCATION_ROW_TRACE: &str = "sidebar-row-location";

/// The sidebar's rows that sit at the list's own inset rather than nested under a project (swarms,
/// the folds).
pub const TOP_ROW_TRACE: &str = "sidebar-row-top";

/// Rows on the sidebar's rhythm in a pane beside it ([`crate::parts::two_line_row`]: a swarm's
/// agents and wakes), at their own edge.
pub const PANE_ROW_TRACE: &str = "pane-row";

/// Home aligns its two-line updates and shorter recent threads on one title column.
pub const HOME_ROW_TRACE: &str = "home-row";

/// Rows on the sidebar's rhythm in a swarm's Board (its tasks, posts and a task's facts), at the
/// Board's edge.
pub const BOARD_ROW_TRACE: &str = "board-row";

/// A batch's item rows in its view, at the batch view's edge.
pub const BATCH_ROW_TRACE: &str = "batch-row";

/// Full-width threads in the project workspace have their own two heights.
pub const SWARM_THREAD_TRACE: &str = "swarm-thread-row";
