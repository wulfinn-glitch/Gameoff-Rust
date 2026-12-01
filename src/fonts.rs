//! Game fonts, embedded in the binary so the web build never flashes the
//! fallback font. Lilita One replaces Bevy's default font everywhere;
//! Luckiest Guy is used for big titles and banners.
//!
//! Lilita One: SIL Open Font License 1.1. Luckiest Guy: Apache License 2.0.
//! See assets/fonts/.

use bevy::prelude::*;

#[derive(Resource)]
pub struct GameFonts {
    pub title: Handle<Font>,
    pub bold: Handle<Font>,
}

/// Call after `DefaultPlugins` are added.
pub fn install_fonts(app: &mut App) {
    let mut fonts = app.world_mut().resource_mut::<Assets<Font>>();

    let body = Font::try_from_bytes(include_bytes!("../assets/fonts/LilitaOne-Regular.ttf").to_vec())
        .expect("body font");
    let _ = fonts.insert(&Handle::<Font>::default(), body);

    let title = fonts.add(
        Font::try_from_bytes(include_bytes!("../assets/fonts/LuckiestGuy-Regular.ttf").to_vec())
            .expect("title font"),
    );
    // Buttons and story lines use the same chunky face as the body.
    let bold = Handle::<Font>::default();

    app.insert_resource(GameFonts { title, bold });
}
