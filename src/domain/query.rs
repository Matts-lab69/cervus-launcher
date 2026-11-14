#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortOrder {
    #[default]
    Name,
    LastPlayed,
    Playtime,
    AddedAt,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LibraryQuery {
    pub search: String,
    pub favorites_only: bool,
    pub sort: SortOrder,
}
