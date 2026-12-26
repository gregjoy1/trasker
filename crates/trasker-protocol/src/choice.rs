/// A value from a short, fixed list. The server and the clients both read it, so
/// they permit the same names.
pub trait Choice: Copy + 'static {
    /// Every value, in the order in which a person reads them.
    const ALL: &'static [Self];

    /// The name in the API and in the command line.
    fn name(self) -> &'static str;

    /// Finds the value with this name.
    #[must_use]
    fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|choice| choice.name() == name)
    }
}

/// Makes an enum, its `Choice`, and its JSON form from one list of names.
macro_rules! choices {
    ($(#[$meta:meta])* $type:ident {
        $($(#[$case_meta:meta])* $case:ident = $name:literal,)+
    }) => {
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
        pub enum $type {
            $($(#[$case_meta])* #[serde(rename = $name)] $case,)+
        }

        impl $crate::Choice for $type {
            const ALL: &'static [Self] = &[$(Self::$case,)+];

            fn name(self) -> &'static str {
                match self {
                    $(Self::$case => $name,)+
                }
            }
        }
    };
}

pub(crate) use choices;
