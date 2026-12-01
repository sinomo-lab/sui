use sui::{batch, column, combine, prelude::*, row};

const INITIAL_SCHEDULE: &str = "2026-07-18 10:00";

fn main() -> Result<()> {
    let theme = DefaultTheme::dark();
    let name = Signal::new(String::new());
    let password = Signal::new(String::new());
    let scheduled_for = Signal::new(INITIAL_SCHEDULE.to_string());
    let submissions = Signal::new(0_u32);

    let password_length = password.select(|text| text.chars().count());
    let can_submit = combine(
        (name.clone(), password_length.clone(), scheduled_for.clone()),
        |(name, length, schedule)| {
            !name.trim().is_empty() && *length >= 8 && !schedule.trim().is_empty()
        },
    );
    let status = combine(
        (
            name.clone(),
            password_length,
            scheduled_for.clone(),
            submissions.clone(),
        ),
        |(name, length, schedule, submissions)| {
            let name = if name.trim().is_empty() {
                "an unnamed user"
            } else {
                name.trim()
            };
            if *submissions == 0 {
                format!("Draft for {name} · {length} password characters · scheduled {schedule}")
            } else {
                format!("Saved {submissions} time(s) for {name} at {schedule}")
            }
        },
    );

    let save_count = submissions.clone();
    let form = column![
        Label::new("Create a profile")
            .theme(theme)
            .font_size(26.0)
            .line_height(32.0)
            .color(theme.palette.text),
        Label::new("Enter a name, password, and local appointment time.")
            .theme(theme)
            .color(theme.palette.text_muted),
        TextInput::new("Display name")
            .bind_value(name.clone())
            .placeholder("Ada Lovelace")
            .min_width(360.0)
            .theme(theme),
        PasswordInput::new("Password")
            .bind_value(password.clone())
            .placeholder("At least eight characters")
            .min_width(360.0)
            .theme(theme),
        DateTimeInput::new("Scheduled for")
            .bind_value(scheduled_for.clone())
            .min_width(360.0)
            .theme(theme),
        row![
            Button::new("Save profile")
                .theme(theme)
                .enabled_from(can_submit)
                .on_press(move || {
                    save_count.update(|count| *count += 1);
                }),
            Button::new("Reset")
                .theme(theme)
                .on_press(move || batch(|| {
                    name.set(String::new());
                    password.set(String::new());
                    scheduled_for.set(INITIAL_SCHEDULE.to_string());
                    submissions.set(0);
                })),
        ]
        .gap(8.0),
        Label::new("")
            .text_from(status)
            .theme(theme)
            .color(theme.palette.text_muted),
    ]
    .gap(12.0);

    let card = Surface::panel(form).theme(theme).padding(Insets::all(20.0));
    let root = Surface::window(card)
        .theme(theme)
        .padding(Insets::all(24.0))
        .fill();

    App::new()
        .window(Window::new("Stateful SUI Form").root(root))
        .run()
}
