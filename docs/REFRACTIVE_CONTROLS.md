# Styles and refractive controls

How the interface draws its own controls over Windows glass: what bends, what
never does, and when the standard controls are used instead.

## Styles

**Settings → Appearance → Style** switches between Classic (the default) and
Melted Glass. Both use the same window, card and dock transparency. Melted Glass
has its own text and status colours, and falls back to opaque surfaces of its own
when glass is unavailable. The choice is stored as `style`, with the values
`classic` and `liquid_glass`.

## Refractive controls (beta)

**Settings → Appearance → Refractive controls (beta)** is on by default in both
styles. It is stored as `beta_refraction`. Turning it off keeps the native
backdrop and uses the standard controls.

Windows composes the Acrylic or Mica backdrop behind the window. The app never
captures or reads the desktop. Only shapes that Glass Mixer draws itself, such as
cards, slider rails and plates, can bend inside a control. Text, app icons and
everything behind the window stay as they are, so a control on an even surface
shows depth but no displacement.

- **Buttons, pickers, segments and the dock** keep a quiet fill and hairline at
  rest. Holding one lifts it into a lens over 180 ms. Letting go or leaving the
  control lowers it again. Keyboard and assistive input act at once, without a
  lens.
- **Segments, tabs and the dock** share one backing. A single neutral pill marks
  the selected entry and slides to the next one.
- **Switches** are a flat track with a round thumb, and lift a lens over the thumb
  while the pointer holds them.
- **Sliders** lift the thumb into a wider capsule during a drag. The rail, the
  filled part and the level meter bend together.
- **Open lists** are translucent. The app cuts its own layer out under the list and
  fills the hole with a blurred copy of the surfaces it drew there, under a neutral
  veil. Nothing sharp shows through, and Windows glass stays visible.

### When the standard controls stay

The pass runs only while the Glass effect is active on the OpenGL renderer. High
contrast, turned-off transparency, a Windows version without system backdrops, a
rejected backdrop and the wgpu fallback all use the standard controls. So does any
control whose frame the pass does not recognize or cannot fit in its budget of
64 textures and 1,048,576 pixels (4 MiB). With Windows animations off, controls
change state without a lift.

### Cost

The pass runs on the CPU after layout. It redraws a texture only when the control
or something behind it changed, and it requests no frames of its own beyond the
short transitions. An idle window stays idle.

### Contrast

Tests compute contrast over every grey that Windows 11 Acrylic produced behind the
window in our measurements: 0 to 146 in the dark theme, 137 to 255 in the light one.

- **Text** keeps at least 4.5:1 in the tested states: resting, hovered, selected and
  held controls, and a pill sliding to another option.
- **Black and White accents** keep at least 3:1 with their fill or their outline. The
  fill alone can be much weaker: in captured frames White reached only 1.07:1 on light
  glass and Black 1.57:1 over a dark window, where the outline marks the control.
- **Rails** keep at least 3:1 under a level meter.

Disabled controls are fainter and have no such floor. These are model values for
neutral backdrops on one machine, not a guarantee for every desktop.

## Preview without audio or settings

`glass-mixer.exe --optics-preview=classic` and `--optics-preview=melted` open the
full window with sample data. The preview starts no audio engine, tray icon,
shortcuts or startup handling, and it neither reads nor saves settings. It can run
beside a normal copy.

| Option | Effect in the preview only |
| --- | --- |
| `--preview-light` | Light theme |
| `--preview-scale=100` (or `125`, `150`, `200`) | App zoom |
| `--preview-pattern` | Diagonal lines, drawn by the app behind the controls |
| `--preview-high-contrast` | Behaves as if Windows high contrast were on |
| `--preview-no-animations` | Behaves as if Windows animations were off |
| `--preview-no-transparency` | Behaves as if Windows transparency were off |
| `--preview-no-backdrop` | Behaves like a Windows version without system backdrops |
| `--preview-replay` | Takes pointer input from standard input, for automated tests |
| `--renderer=wgpu` | Uses the opaque fallback renderer |

An unknown `--preview-` or `--optics-` option, or a `--preview-` option without
`--optics-preview`, ends the program instead of starting the normal mixer.
`--renderer=wgpu` on its own starts the normal mixer with the fallback renderer.
