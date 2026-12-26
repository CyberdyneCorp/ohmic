# The oscilloscope

`mountScope` in `index.ts` gives the handle that `src/contracts/parts.ts` describes.

| Folder | Holds |
| --- | --- |
| `dsp` | Signal processing on plain arrays. It knows nothing of the page |
| `model` | The settings (`state.ts`), curves of a result, channels, axes. A `Scene` is a table with its settings |
| `views` | One function for each view, from a scene to a `Plot`: what to draw, as data |
| `draw` | The painter, which draws any `Plot` on a canvas |
| `ui` | Knobs, choices, tables, pointer and keys |

`scope.ts` connects them: a control changes the state, the state gives a scene, the scene a plot. A new view
needs a name in `state.ts`, a function in `views/index.ts` and its controls in `ui/controls.ts`.

## Numbers

- **Peaks.** `dsp/decimate.ts` keeps the first, lowest, highest and last point of every column of pixels, so a
  spike of one point stays visible at every zoom.
- **Equal time steps.** Spectra need them, and the simulator chooses its own. `dsp/resample.ts` puts a cubic
  through the neighbouring points: with n points in a period, the error of a sine stays below 36.5 / n^4 of its
  amplitude. Beside corners it uses the smoother side only, so edges do not ring. The scope shows an estimate of
  the RMS error, taken by predicting points from their neighbours. Nothing is filtered: frequencies above half
  the sampling rate fold back.
- **Levels** are RMS values. A sine has its level whatever the window; densities are divided by the noise
  bandwidth of the window. Lines between bins are corrected with the known shape of the window.
- **Whole periods.** The time range is cut to whole periods where the signal repeats. The automatic window is
  rectangular for fewer than 16 of them, Blackman-Harris for more, and Hann where nothing repeats.
- **THD** takes the chosen harmonics relative to the fundamental. THD+N and SINAD take everything but the
  fundamental and the mean; SNR leaves the harmonics out; SFDR compares with the highest other line.
- **Margins** take the gain T of a loop whose closed gain has 1 + T below. Of several crossings, the one with
  the smallest margin counts.
