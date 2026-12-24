# Trial board

This board only tries the layout work: whether a dense board can be written as
KiCad files, checked in CI and changed later. It is not a module of the device
and has no revision, no part on it is selected for the device, and it is not
meant to be made. It holds one instance of each hard task that the boards of
the device will have:

- a connector with 40 contacts at a pitch of 0.35 mm (J2), every contact
  connected and every signal routed out of its footprint. The +3V3 contacts
  feed no load of the converter's full current;
- a QFN with 56 pins at a pitch of 0.4 mm and a thermal pad (U1), with a
  capacitor at every supply pin; pins 48 and 49 share one;
- a differential pair of 90 ohms from a USB-C receptacle (J1) to the QFN;
- a buck converter for 1 A (U2, L1, C1, C2, R7, R8);
- a ground plane that no track cuts.

The flash memory (U3) has neither a boot button nor a pull-up at its select
input: there is no firmware to load, and the debug port of U1 is on J2.

## Layers

| Layer | Use | Thickness |
| --- | --- | --- |
| `F.Cu` | Parts, signals, the copper of the converter | 0.035 mm |
| dielectric 1 | | 0.09 mm, relative permittivity 4.5 |
| `In1.Cu` | Ground, without tracks | 0.025 mm |
| dielectric 2 | | 1.28 mm, relative permittivity 4.5 |
| `In2.Cu` | +3V3, without tracks | 0.025 mm |
| dielectric 3 | | 0.09 mm, relative permittivity 4.5 |
| `B.Cu` | Signals, ground around them | 0.035 mm |

The thicknesses and the permittivity are those of the public KiCad files of
the [Raspberry Pi CM5 IO Board, revision 2][cm5io]. With 0.01 mm of solder
mask on each side the board is 1.6 mm thick. No manufacturer has confirmed this
stackup for this board.

## The 90 ohm pair

Tracks of 0.147 mm with a gap of 0.253 mm on `F.Cu`, over the ground of
`In1.Cu`: the values of the class `90R` in the same KiCad files. The ground of
`F.Cu` keeps at least 0.3 mm away from the tracks of the pair, so that the pair
is a microstrip and not a coplanar line; only the ground contacts of parts and
the tracks to them come nearer. Its impedance was calculated in three ways, with
H = 0.09 mm, T = 0.035 mm, W = 0.147 mm, S = 0.253 mm and a relative
permittivity Er = 4.5:

1. With the two formulas of a [data sheet of Texas Instruments][ti], section
   “PCB layout considerations”:

   ```text
   Z0    = 87 / sqrt(Er + 1.41) * ln(5.98 H / (0.8 W + T))    = 45.1 ohms
   Zdiff = 2 Z0 (1 - 0.48 exp(-0.96 S / H))                   = 87.3 ohms
   ```

2. With a two-dimensional field solution of the odd mode, by finite
   differences and again by boundary elements: 92.5 and 93.9 ohms for bare
   copper, 89.4 and 90.6 ohms under 0.01 mm of solder mask with a relative
   permittivity of 3.5, which is an assumption.
3. With the formulas of KiCad's own calculator: 102.0 ohms. They take the
   copper as infinitely thin in one step, which reads too high here, where the
   copper is more than a third as thick as the dielectric.

The field solution is taken as the result: 90 to 94 ohms. A dielectric of 0.08
or 0.10 mm in place of 0.09 mm moves it to 85 or 95 ohms.

## Rules of this board

Besides the limits and the classes of the project file,
[`trial-board.kicad_dru`](trial-board.kicad_dru) holds four rules:

- the width of the USB pair;
- the gap, the uncoupled length (at most 5 mm) and the difference in length
  (at most 1 mm) of the USB pair. Both lengths are totals of the copper, and
  the receptacle needs both contacts of each signal joined: these 1 mm of
  difference are less than 10 ps;
- the width of the copper from the core regulator of U1 to its capacitor C5,
  with `fromTo()`;
- the distance between the switch node and the feedback node of the converter.

## Libraries

Every symbol, and every footprint but one, is of KiCad 10.0.9.
`Connector_Trial.pretty` holds the footprint of J2, drawn from the land pattern
that its manufacturer publishes; its odd contacts are in the lower row, as in
KiCad's own footprints of this kind of connector. The name of the library
starts with `Connector` because the symbol of J2 asks for such a footprint.

[cm5io]: https://pip.raspberrypi.com/categories/1098-design-files
[ti]: https://www.ti.com/lit/ds/symlink/dp83848-ep.pdf
