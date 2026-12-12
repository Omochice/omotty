//! The faces egui draws the dashboard with, looked up among the system's installed fonts by family name.

use egui::{FontData, FontDefinitions};
use fontdb::{Database, Family, Query};

/// A Japanese face put after egui's own, whose built-in faces have no CJK glyphs.
const CJK_FALLBACK: &str = "Hiragino Sans";

/// egui's built-in faces with `primary`, when it is installed, in front of them and a CJK face behind them.
pub fn definitions(primary: Option<&str>) -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let mut database = Database::new();
    database.load_system_fonts();
    if let Some(family) = primary.and_then(|family| load(&mut fonts, &database, family)) {
        for list in fonts.families.values_mut() {
            list.insert(0, family.clone());
        }
    }
    if let Some(family) = load(&mut fonts, &database, CJK_FALLBACK) {
        for list in fonts.families.values_mut() {
            list.push(family.clone());
        }
    }
    fonts
}

/// Adds the regular face of `family` to `fonts`, returning the name it is filed under, or `None` when it is not installed.
fn load(fonts: &mut FontDefinitions, database: &Database, family: &str) -> Option<String> {
    let id = database.query(&Query {
        families: &[Family::Name(family)],
        ..Query::default()
    })?;
    let data = database.with_face_data(id, |bytes, index| {
        let mut data = FontData::from_owned(bytes.to_vec());
        data.index = index;
        data
    })?;
    fonts.font_data.insert(family.to_owned(), data.into());
    Some(family.to_owned())
}
