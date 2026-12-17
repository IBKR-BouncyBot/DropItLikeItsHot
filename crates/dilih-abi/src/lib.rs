//! The contracts between the dilih engine's crates, as plain types.
//!
//! Two groups of types live here (the first still to come), so that the crates
//! on either side of a contract do not depend on each other:
//!
//! * **guest types**: the title's addresses and ranges, and the layouts of
//!   the console's structures, each asserted by size and field offset;
//! * the **GPU binding ABI**, shared by the shader translator and the
//!   D3D12 backend: the table word (a view's place in the one view heap
//!   with its shift packed in), the binding plan of a program (which of its
//!   descriptor accesses have a fixed place and which are computed when it
//!   runs), the word blocks the host fills for the fixed ones, and the root
//!   layout that reserves their slots ([`binding`]).
//!
//! It may depend on `dilih-core` only, and names no Windows type.

pub mod binding;
