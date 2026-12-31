//! Alert cards with actions, drawn like the panel.

use super::canvas::{Align, Canvas, Rect, Weight};
use super::panel::WIDTH;
use super::theme::Palette;
use crate::i18n::{Chip, Text};

const CARD: f32 = 124.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Subject {
    Device(String),
    Heat(Chip),
}

pub struct Card {
    pub subject: Subject,
    pub icon: &'static str,
    pub title: String,
    pub detail: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Answer {
    /// Clicked outside of the buttons.
    Open,
    Remind,
    SeeSystem,
    MuteToday,
}

/// Card index and what was chosen on it.
pub type Pick = (usize, Answer);

pub fn height(cards: &[Card]) -> f32 {
    CARD * cards.len() as f32
}

pub fn draw(c: &Canvas, cards: &[Card], p: &Palette, t: &Text, hover: Option<Pick>) -> Vec<(Rect, Pick)> {
    let mut hits = Vec::new();
    c.begin(p.card);
    for (i, card) in cards.iter().enumerate() {
        let r = Rect::new(0.0, CARD * i as f32, WIDTH, CARD).inset(16.0);
        if i > 0 {
            c.fill(Rect::new(0.0, r.y - 16.0, WIDTH, 1.0), 0.0, p.line);
        }
        c.icon(card.icon, r.x, r.y, 24.0, p.warn, 1.7);
        let text = Rect::new(r.x + 38.0, r.y, r.w - 38.0, 20.0);
        c.text(&card.title, text, 14.0, Weight::Strong, Align::Left, p.text);
        c.text(&card.detail, Rect { y: r.y + 22.0, ..text }, 14.0, Weight::Normal, Align::Left, p.muted);
        let first = match card.subject {
            Subject::Device(_) => (t.remind, Answer::Remind),
            Subject::Heat(_) => (t.see_system, Answer::SeeSystem),
        };
        let w = (r.w - 8.0) / 2.0;
        for (n, (label, answer)) in [first, (t.mute_today, Answer::MuteToday)].into_iter().enumerate() {
            let b = Rect::new(r.x + (w + 8.0) * n as f32, r.y + 56.0, w, 36.0);
            c.fill(b, 6.0, p.raised);
            if hover == Some((i, answer)) {
                c.stroke(b.inset(0.5), 6.0, p.muted, 1.0);
            }
            c.text(label, b, 14.0, Weight::Normal, Align::Center, p.text);
            hits.push((b, (i, answer)));
        }
        // Last, so the buttons win.
        hits.push((r.inset(-16.0), (i, Answer::Open)));
    }
    hits
}
