//! The original's Powerline themes.

use crate::color::ColorLevel;

/// Colors that a line's widgets take in turn.
#[derive(Debug, Clone, Copy)]
pub struct Colors {
    pub foregrounds: [&'static str; 5],
    pub backgrounds: [&'static str; 5],
}

struct Theme {
    name: &'static str,
    ansi16: Colors,
    ansi256: Colors,
    truecolor: Colors,
}

/// `None` for a name that no theme has, such as `custom`.
pub fn get(name: &str, level: ColorLevel) -> Option<Colors> {
    let theme = THEMES.iter().find(|theme| theme.name == name)?;
    Some(match level {
        ColorLevel::None | ColorLevel::Ansi16 => theme.ansi16,
        ColorLevel::Ansi256 => theme.ansi256,
        ColorLevel::Truecolor => theme.truecolor,
    })
}

pub fn count() -> usize {
    THEMES.len()
}

const THEMES: &[Theme] = &[
    Theme {
        name: "nord",
        ansi16: Colors {
            foregrounds: ["black", "brightWhite", "brightWhite", "black", "black"],
            backgrounds: [
                "bgBrightCyan",
                "bgBrightBlack",
                "bgBlue",
                "bgBrightYellow",
                "bgBrightGreen",
            ],
        },
        ansi256: Colors {
            foregrounds: [
                "ansi256:16",
                "ansi256:254",
                "ansi256:231",
                "ansi256:231",
                "ansi256:16",
            ],
            backgrounds: [
                "ansi256:73",
                "ansi256:239",
                "ansi256:25",
                "ansi256:96",
                "ansi256:152",
            ],
        },
        truecolor: Colors {
            foregrounds: [
                "hex:2E3440",
                "hex:D8DEE9",
                "hex:FDF6E3",
                "hex:2E3440",
                "hex:2E3440",
            ],
            backgrounds: [
                "hex:88C0D0",
                "hex:4C566A",
                "hex:5E81AC",
                "hex:B48EAD",
                "hex:A3BE8C",
            ],
        },
    },
    Theme {
        name: "nord-aurora",
        ansi16: Colors {
            foregrounds: ["brightWhite", "black", "black", "black", "black"],
            backgrounds: [
                "bgRed",
                "bgBrightYellow",
                "bgBrightBlue",
                "bgGreen",
                "bgBrightMagenta",
            ],
        },
        ansi256: Colors {
            foregrounds: [
                "ansi256:231",
                "ansi256:16",
                "ansi256:231",
                "ansi256:16",
                "ansi256:16",
            ],
            backgrounds: [
                "ansi256:131",
                "ansi256:220",
                "ansi256:68",
                "ansi256:108",
                "ansi256:176",
            ],
        },
        truecolor: Colors {
            foregrounds: [
                "hex:ECEFF4",
                "hex:2E3440",
                "hex:FDF6E3",
                "hex:2E3440",
                "hex:2E3440",
            ],
            backgrounds: [
                "hex:BF616A",
                "hex:EBCB8B",
                "hex:5E81AC",
                "hex:A3BE8C",
                "hex:B48EAD",
            ],
        },
    },
    Theme {
        name: "monokai",
        ansi16: Colors {
            foregrounds: ["black", "brightWhite", "black", "white", "black"],
            backgrounds: [
                "bgBrightGreen",
                "bgBrightBlack",
                "bgBrightYellow",
                "bgMagenta",
                "bgBrightCyan",
            ],
        },
        ansi256: Colors {
            foregrounds: [
                "ansi256:235",
                "ansi256:255",
                "ansi256:235",
                "ansi256:16",
                "ansi256:235",
            ],
            backgrounds: [
                "ansi256:148",
                "ansi256:238",
                "ansi256:186",
                "ansi256:141",
                "ansi256:81",
            ],
        },
        truecolor: Colors {
            foregrounds: [
                "hex:272822",
                "hex:F8F8F2",
                "hex:272822",
                "hex:272822",
                "hex:272822",
            ],
            backgrounds: [
                "hex:A6E22E",
                "hex:49483E",
                "hex:E6DB74",
                "hex:AE81FF",
                "hex:66D9EF",
            ],
        },
    },
    Theme {
        name: "solarized",
        ansi16: Colors {
            foregrounds: ["brightWhite", "black", "brightWhite", "black", "black"],
            backgrounds: [
                "bgBlue",
                "bgBrightYellow",
                "bgBrightBlack",
                "bgCyan",
                "bgBrightWhite",
            ],
        },
        ansi256: Colors {
            foregrounds: [
                "ansi256:231",
                "ansi256:234",
                "ansi256:254",
                "ansi256:16",
                "ansi256:234",
            ],
            backgrounds: [
                "ansi256:33",
                "ansi256:136",
                "ansi256:240",
                "ansi256:37",
                "ansi256:254",
            ],
        },
        truecolor: Colors {
            foregrounds: [
                "hex:073642",
                "hex:073642",
                "hex:FDF6E3",
                "hex:073642",
                "hex:073642",
            ],
            backgrounds: [
                "hex:268BD2",
                "hex:B58900",
                "hex:586E75",
                "hex:2AA198",
                "hex:EEE8D5",
            ],
        },
    },
    Theme {
        name: "minimal",
        ansi16: Colors {
            foregrounds: ["brightWhite", "black", "white", "black", "black"],
            backgrounds: [
                "bgBrightBlack",
                "bgBrightWhite",
                "bgBlack",
                "bgWhite",
                "bgBrightWhite",
            ],
        },
        ansi256: Colors {
            foregrounds: [
                "ansi256:255",
                "ansi256:232",
                "ansi256:255",
                "ansi256:232",
                "ansi256:252",
            ],
            backgrounds: [
                "ansi256:240",
                "ansi256:251",
                "ansi256:233",
                "ansi256:248",
                "ansi256:236",
            ],
        },
        truecolor: Colors {
            foregrounds: [
                "hex:FFFFFF",
                "hex:1C1C1C",
                "hex:FFFFFF",
                "hex:1C1C1C",
                "hex:E4E4E4",
            ],
            backgrounds: [
                "hex:585858",
                "hex:D0D0D0",
                "hex:1A1A1A",
                "hex:A8A8A8",
                "hex:303030",
            ],
        },
    },
    Theme {
        name: "dracula",
        ansi16: Colors {
            foregrounds: ["brightWhite", "black", "brightWhite", "black", "white"],
            backgrounds: [
                "bgMagenta",
                "bgBrightWhite",
                "bgRed",
                "bgBrightCyan",
                "bgBrightBlack",
            ],
        },
        ansi256: Colors {
            foregrounds: [
                "ansi256:235",
                "ansi256:235",
                "ansi256:235",
                "ansi256:235",
                "ansi256:231",
            ],
            backgrounds: [
                "ansi256:141",
                "ansi256:253",
                "ansi256:204",
                "ansi256:117",
                "ansi256:236",
            ],
        },
        truecolor: Colors {
            foregrounds: [
                "hex:282A36",
                "hex:282A36",
                "hex:282A36",
                "hex:282A36",
                "hex:F8F8F2",
            ],
            backgrounds: [
                "hex:BD93F9",
                "hex:F8F8F2",
                "hex:FF5555",
                "hex:8BE9FD",
                "hex:44475A",
            ],
        },
    },
    Theme {
        name: "catppuccin",
        ansi16: Colors {
            foregrounds: ["black", "brightWhite", "black", "brightWhite", "black"],
            backgrounds: [
                "bgBrightMagenta",
                "bgBrightBlack",
                "bgBrightGreen",
                "bgBlue",
                "bgBrightYellow",
            ],
        },
        ansi256: Colors {
            foregrounds: [
                "ansi256:235",
                "ansi256:255",
                "ansi256:235",
                "ansi256:235",
                "ansi256:235",
            ],
            backgrounds: [
                "ansi256:176",
                "ansi256:238",
                "ansi256:150",
                "ansi256:210",
                "ansi256:111",
            ],
        },
        truecolor: Colors {
            foregrounds: [
                "hex:1E1E2E",
                "hex:CDD6F4",
                "hex:1E1E2E",
                "hex:1E1E2E",
                "hex:CDD6F4",
            ],
            backgrounds: [
                "hex:CBA6F7",
                "hex:45475A",
                "hex:A6E3A1",
                "hex:F38BA8",
                "hex:585B70",
            ],
        },
    },
    Theme {
        name: "gruvbox",
        ansi16: Colors {
            foregrounds: ["brightWhite", "black", "black", "brightWhite", "black"],
            backgrounds: [
                "bgRed",
                "bgBrightYellow",
                "bgBrightWhite",
                "bgBlue",
                "bgBrightGreen",
            ],
        },
        ansi256: Colors {
            foregrounds: [
                "ansi256:16",
                "ansi256:235",
                "ansi256:235",
                "ansi256:16",
                "ansi256:235",
            ],
            backgrounds: [
                "ansi256:167",
                "ansi256:214",
                "ansi256:246",
                "ansi256:109",
                "ansi256:142",
            ],
        },
        truecolor: Colors {
            foregrounds: [
                "hex:EBDBB2",
                "hex:282828",
                "hex:282828",
                "hex:FDF6E3",
                "hex:282828",
            ],
            backgrounds: [
                "hex:CC241D",
                "hex:FABD2F",
                "hex:A89984",
                "hex:458588",
                "hex:98971A",
            ],
        },
    },
    Theme {
        name: "onedark",
        ansi16: Colors {
            foregrounds: ["black", "brightWhite", "black", "brightWhite", "black"],
            backgrounds: [
                "bgBrightBlue",
                "bgBrightBlack",
                "bgBrightGreen",
                "bgRed",
                "bgBrightYellow",
            ],
        },
        ansi256: Colors {
            foregrounds: [
                "ansi256:235",
                "ansi256:251",
                "ansi256:235",
                "ansi256:16",
                "ansi256:235",
            ],
            backgrounds: [
                "ansi256:75",
                "ansi256:237",
                "ansi256:114",
                "ansi256:204",
                "ansi256:180",
            ],
        },
        truecolor: Colors {
            foregrounds: [
                "hex:282C34",
                "hex:ABB2BF",
                "hex:282C34",
                "hex:282C34",
                "hex:282C34",
            ],
            backgrounds: [
                "hex:61AFEF",
                "hex:3E4452",
                "hex:98C379",
                "hex:E06C75",
                "hex:E5C07B",
            ],
        },
    },
    Theme {
        name: "tokyonight",
        ansi16: Colors {
            foregrounds: ["brightWhite", "black", "brightWhite", "black", "black"],
            backgrounds: [
                "bgBlue",
                "bgBrightWhite",
                "bgMagenta",
                "bgBrightYellow",
                "bgBrightCyan",
            ],
        },
        ansi256: Colors {
            foregrounds: [
                "ansi256:16",
                "ansi256:234",
                "ansi256:16",
                "ansi256:234",
                "ansi256:234",
            ],
            backgrounds: [
                "ansi256:111",
                "ansi256:248",
                "ansi256:176",
                "ansi256:221",
                "ansi256:80",
            ],
        },
        truecolor: Colors {
            foregrounds: [
                "hex:1A1B26",
                "hex:1A1B26",
                "hex:1A1B26",
                "hex:1A1B26",
                "hex:1A1B26",
            ],
            backgrounds: [
                "hex:7AA2F7",
                "hex:D5D6DB",
                "hex:BB9AF7",
                "hex:E0AF68",
                "hex:7DCFFF",
            ],
        },
    },
];
