# vendor

`nih_plug_egui` from nih-plug rev de421011 (ISC licence, by Robbert van der Helm), with two changes:

- `EguiState::set_requested_size` is public, so dvd.step can grow and shrink its window with the number of lanes.
- feature `no_srgb` (used only for screenshots under Xvfb/Mesa).
