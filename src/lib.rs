//! Public facade. The core has no language dependencies.
#[cfg(feature = "prolog")]
pub use lam_prolog as prolog;
#[cfg(feature = "prolog")]
pub type DefaultHost = prolog::Prolog;
#[cfg(not(feature = "prolog"))]
pub type DefaultHost = ();
pub type Machine = lam_core::core::Vm<DefaultHost>;
pub mod machine {
    pub use lam_core::machine::*;
    pub type Program = lam_core::machine::Program<crate::DefaultHost>;
    pub mod core {
        pub use crate::Machine;
        pub use lam_core::core::*;
    }
    pub mod choice_point {
        pub type ChoicePoint<R = <crate::DefaultHost as super::host::Host>::Retry> =
            lam_core::machine::choice_point::ChoicePoint<R>;
    }
}
pub use machine::{arithmetic, core, error_handling, instruction, term};

#[cfg(feature = "datalog")]
pub use lam_datalog as datalog;

#[cfg(feature = "prolang")]
pub use lam_prolang as prolang;
