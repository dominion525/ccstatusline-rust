//! Questions and messages that take the place of a screen.

use iocraft::prelude::*;

use crate::menu::{self, Entry, Row};

/// The choice that is highlighted, when the answer is yes or no.
pub fn yes_or_no() -> Vec<Row<bool>> {
    vec![Some(Entry::new(true, "Yes")), Some(Entry::new(false, "No"))]
}

pub struct Question<T> {
    pub message: String,
    /// What is done if the answer is yes.
    pub action: T,
    pub is_yes: bool,
}

impl<T> Question<T> {
    pub fn new(message: String, action: T) -> Self {
        Question {
            message,
            action,
            is_yes: true,
        }
    }

    pub fn view(&self) -> AnyElement<'static> {
        element! {
            View(flex_direction: FlexDirection::Column) {
                Text(content: self.message.clone())
                View(margin_top: 1) {
                    #(menu::view(&yes_or_no(), self.is_yes, Color::Cyan))
                }
            }
        }
        .into()
    }
}

/// A message to read before going on.
pub struct Notice {
    pub title: &'static str,
    pub message: String,
    pub color: Color,
    pub then_exit: bool,
}

impl Notice {
    pub fn view(&self) -> AnyElement<'static> {
        let rows = [Some(Entry::new((), "Continue"))];
        element! {
            View(flex_direction: FlexDirection::Column) {
                Text(content: self.title, weight: Weight::Bold)
                View(margin_top: 1) {
                    Text(content: self.message.clone(), color: self.color)
                }
                View(margin_top: 1) {
                    #(menu::view(&rows, (), Color::Cyan))
                }
            }
        }
        .into()
    }
}
