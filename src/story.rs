//! Typewriter story intro. The last few pages teach the controls as part of
//! the tale, with the keys bouncing so they stand out.

use bevy::prelude::*;
use bevy_pretty_text::prelude::*;

use crate::fonts::GameFonts;
use crate::states::GameState;

/// Each entry is one page, in `bevy_pretty_text` syntax:
/// `[text](effect, color)` styles a span, `|0.5|` pauses the typewriter.
const PAGES: &[&str] = &[
    "Long ago, the grid was quiet.|0.6|\nJust light, and lines, and silence.",
    "Then the [Wardens](red, shake(0.6)) came.|0.5|\nThey did not talk.|0.4| They only fired.",
    "Everyone ran.|0.6|\nOne small blob did [not](yellow).",
    "He walked the grid with [W A S D](bounce, yellow).",
    "When a Warden caught his eye,|0.3|\nhe pressed [TAB](bounce, yellow) and never looked away.",
    "Locked on, [A](bounce, yellow) and [D](bounce, yellow) carried him around his foe.|0.4|\nA quick double tap was a [sidestep](wave, aqua).",
    "Double tap [W](bounce, yellow) to lunge in.|0.3|\nDouble tap [S](bounce, yellow) to slip away.|0.3|\nOr just hit [SPACE](bounce, yellow) to dodge.",
    "In those days,|0.3| he struck back with [E](bounce, yellow).|0.4|\nThree times, if he was quick.",
    "And when the bullets came,|0.3|\nhe tapped [Q](bounce, aqua) at the [last moment](wave, aqua)|0.3|\nand sent them home.",
    "Holding [Q](bounce, aqua) would only block.|0.4|\nAnd blocking wears you [down](red).",
    "This is how he did it.",
];

const TYPE_SPEED: f32 = 34.0;

#[derive(Resource, Default)]
pub struct StoryProgress {
    page: usize,
}

#[derive(Component)]
pub struct StoryRoot;

#[derive(Component)]
pub struct StoryText;

#[derive(Component)]
pub struct StoryHint;

pub fn enter_story(mut commands: Commands, fonts: Res<GameFonts>) {
    commands.insert_resource(StoryProgress::default());

    let root = commands
        .spawn((
            StoryRoot,
            DespawnOnExit(GameState::Story),
            Node {
                width: Val::Percent(100.0),
                height: Val::Percent(100.0),
                flex_direction: FlexDirection::Column,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                padding: UiRect::horizontal(Val::Px(48.0)),
                ..default()
            },
            BackgroundColor(Color::srgba(0.0, 0.0, 0.0, 0.55)),
        ))
        .id();

    // Footer hints.
    commands.spawn((
        DespawnOnExit(GameState::Story),
        StoryHint,
        pretty!("[space](breathe, yellow) to continue"),
        TextFont::from_font_size(16.0),
        TextColor(Color::srgba(1.0, 1.0, 1.0, 0.6)),
        Visibility::Hidden,
        Node {
            position_type: PositionType::Absolute,
            bottom: Val::Px(48.0),
            ..default()
        },
        ChildOf(root),
    ));
    commands.spawn((
        DespawnOnExit(GameState::Story),
        Text::new("esc to skip"),
        TextFont::from_font_size(12.0),
        TextColor(Color::srgba(1.0, 1.0, 1.0, 0.3)),
        Node {
            position_type: PositionType::Absolute,
            top: Val::Px(16.0),
            right: Val::Px(16.0),
            ..default()
        },
        ChildOf(root),
    ));

    commands.insert_resource(StoryFont(fonts.bold.clone()));
    spawn_page(&mut commands, root, 0, &fonts.bold);
}

#[derive(Resource)]
pub struct StoryFont(Handle<Font>);

fn spawn_page(commands: &mut Commands, root: Entity, page: usize, font: &Handle<Font>) {
    let Some(src) = PAGES.get(page) else { return };
    let Ok(text) = PrettyParser::bundle(src) else {
        warn!("Bad story markup on page {page}");
        return;
    };

    commands.spawn((
        StoryText,
        text,
        Typewriter::new(TYPE_SPEED),
        TextFont::from_font_size(30.0).with_font(font.clone()),
        TextLayout::new_with_justify(Justify::Center),
        ChildOf(root),
    ));
}

pub fn advance_story(
    mut commands: Commands,
    keys: Res<ButtonInput<KeyCode>>,
    mouse: Res<ButtonInput<MouseButton>>,
    mut progress: ResMut<StoryProgress>,
    mut next: ResMut<NextState<GameState>>,
    root_q: Query<Entity, With<StoryRoot>>,
    text_q: Query<(Entity, Has<Typewriter>), With<StoryText>>,
    mut hint_q: Query<&mut Visibility, With<StoryHint>>,
    font: Res<StoryFont>,
) {
    if keys.just_pressed(KeyCode::Escape) {
        next.set(GameState::Menu);
        return;
    }

    let typing = text_q.iter().any(|(_, t)| t);
    if let Ok(mut vis) = hint_q.single_mut() {
        *vis = if typing { Visibility::Hidden } else { Visibility::Inherited };
    }

    let pressed = keys.any_just_pressed([KeyCode::Space, KeyCode::Enter])
        || mouse.just_pressed(MouseButton::Left);
    if !pressed {
        return;
    }

    // First press finishes the line, second press turns the page.
    if typing {
        for (e, t) in &text_q {
            if t {
                commands.entity(e).insert(FinishTypewriter);
            }
        }
        return;
    }

    for (e, _) in &text_q {
        commands.entity(e).despawn();
    }

    progress.page += 1;
    if progress.page >= PAGES.len() {
        next.set(GameState::Menu);
        return;
    }

    if let Ok(root) = root_q.single() {
        spawn_page(&mut commands, root, progress.page, &font.0);
    }
}
