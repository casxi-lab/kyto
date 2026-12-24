# Check board

This small KiCad project belongs to the
[checks of design files](../../../CONTRIBUTING.md#checking-design-files). It
holds one instance of what they judge, and the negative cases break copies of
it. It is not a design of the device, and it is not meant to be made. Its
parts are placeholders that were not selected for anything.

Two violations are there on purpose, each excluded with a reason in the
project file: a via that is connected on one layer only, and a no-connect
flag that marks no pin. They show that such an exclusion passes.

The negative cases in `xtask/src/design.rs` replace parts of these files as
text, so a change of the board may need a change there.
