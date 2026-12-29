//! Modes for external proposals and identity verification.
use std::str::FromStr;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ProposalMode {
    Conditional,
    Active,
    Independent,
    #[default]
    Parallel,
    Perspectives,
}
impl FromStr for ProposalMode {
    type Err = &'static str;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "conditional" => Ok(Self::Conditional),
            "active" => Ok(Self::Active),
            "parallel" => Ok(Self::Parallel),
            "independent" => Ok(Self::Independent),
            "perspectives" => Ok(Self::Perspectives),
            _ => Err("unknown book proposal mode"),
        }
    }
}
impl ProposalMode {
    pub(super) fn separate(self) -> bool {
        matches!(
            self,
            Self::Independent | Self::Parallel | Self::Perspectives
        )
    }
    pub(super) fn instruction(self, separate_call: bool) -> &'static str {
        match (self, separate_call) {
            (Self::Conditional, _) => {
                "In the catalog phase, return proposals=[] when selected same-language catalog works already address the main questions and provide useful extension, even with fewer than five works. Otherwise use your knowledge of published books to propose 2–5 reliable specific books that address the uncovered inquiry, each with title and one author. With no catalog candidates, still propose suitable books based on the discussion or topic."
            }
            (Self::Active, _) => {
                "In the catalog phase, even when the catalog covers the question, also propose 2–5 relevant published works outside the supplied catalog with title and one author when reliable. Prefer fewer or none to guessing."
            }
            (_, false) => {
                "Select catalog books only. Return proposals=[]. A separate step handles external proposals."
            }
            (Self::Independent | Self::Parallel, true) => {
                "Independently propose 2–5 relevant published works with title and one author when reliable. Return picks=[] and content_requests=[]. Prefer fewer or none to guessing."
            }
            (Self::Perspectives, true) => {
                "Independently propose 2–5 relevant published works with title and one author when reliable. Explore support, challenges and extensions of the student's own thinking without forcing any position. Return picks=[] and content_requests=[]. Prefer fewer or none to guessing."
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum LookupMode {
    BraveFirst,
    Fallback,
    #[default]
    GoogleFirst,
    CrossCheck,
}
impl FromStr for LookupMode {
    type Err = &'static str;
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "brave_first" => Ok(Self::BraveFirst),
            "fallback" => Ok(Self::Fallback),
            "google_first" => Ok(Self::GoogleFirst),
            "cross_check" => Ok(Self::CrossCheck),
            _ => Err("unknown book lookup mode"),
        }
    }
}
