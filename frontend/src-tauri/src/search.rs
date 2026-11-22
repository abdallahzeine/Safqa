#![cfg(windows)]

pub(crate) fn literal_search_term(search: Option<&str>) -> Option<&str> {
    search.map(str::trim).filter(|value| !value.is_empty())
}
