//! The records that the workbench apps share, and the rules that hold for them
//! whichever app they are entered in. Nothing here knows about a database, a
//! web page or a window.
pub mod calibration;
mod code;
mod device;
mod lab;
mod role;

pub use calibration::{Calibration, Lasts, Quantity, Standing};
pub use code::{CodeError, DeviceCode};
pub use device::{DeviceDetails, DeviceKind, FieldError};
pub use lab::{LabDetails, PersonDetails};
pub use role::Role;
