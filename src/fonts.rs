//! Game fonts, embedded in the binary so the web build never flashes the
//! fallback font. Chakra Petch replaces Bevy's default font everywhere;
//! Bungee is used for big titles.
//!
//! Both are SIL Open Font License 1.1 (see assets/fonts/*-OFL.txt).

use bevy::prelude::*;

#[derive(Resource)]
pub struct GameFonts {
    pub title: Handle<Font>,
    pub bold: Handle<Font>,
}

/// Call after `DefaultPlugins` are added.
pub fn install_fonts(app: &mut App) {
    let mut fonts = app.world_mut().resource_mut::<Assets<Font>>();

    let body = Font::try_from_bytes(include_bytes!("../assets/fonts/ChakraPetch-Medium.ttf").to_vec())
        .expect("body font");
    let _ = fonts.insert(&Handle::<Font>::default(), body);

    let title = fonts.add(
        Font::try_from_bytes(include_bytes!("../assets/fonts/Bungee-Regular.ttf").to_vec())
            .expect("title font"),
    );
    let bold = fonts.add(
        Font::try_from_bytes(include_bytes!("../assets/fonts/ChakraPetch-Bold.ttf").to_vec())
            .expect("bold font"),
    );

    app.insert_resource(GameFonts { title, bold });
}
