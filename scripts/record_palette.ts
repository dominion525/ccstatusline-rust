// Records how the original ccstatusline's grid of the 256 colors works, for
// palette.rs to compare this port against: for each color, what it is called, the
// color of its marker and where the arrow keys go from it. Then where the grid
// starts for some colors.
//
// Usage: bun scripts/record_palette.ts <directory of ccstatusline's source, with its dependencies>
import { writeFileSync } from 'node:fs';
import { resolve } from 'node:path';

const source = process.argv[2];
if (!source)
    throw new Error('usage: bun scripts/record_palette.ts <source directory>');

const { colorToPaletteIndex, getPaletteLabel, getPaletteMarkerColor, movePaletteIndex } = await import(resolve(source, 'src/tui/components/color-menu/palette.ts'));
const { default: chalk } = await import(resolve(source, 'node_modules/chalk/source/index.js'));
const { getAvailableBackgroundColorsForUI, getAvailableColorsForUI, updateColorMap } = await import(resolve(source, 'src/utils/colors.ts'));

// The output isn't a terminal, where named colors would have no codes
chalk.level = 3;
updateColorMap();

const cells = Array.from({ length: 256 }, (_, index) => ({
    label: getPaletteLabel(index),
    marker: getPaletteMarkerColor(index),
    moves: ['up', 'down', 'left', 'right'].map(direction => movePaletteIndex(index, direction))
}));
const names = [...getAvailableColorsForUI(), ...getAvailableBackgroundColorsForUI()].map(({ value }) => value);
const colors = [...names, 'ansi256:0', 'ansi256:208', 'ansi256:256', 'ansi256:x', 'hex:ff8800', 'hex:FF8800', 'hex:080808', 'hex:ff880', 'gradient:retro', 'dim'];
const starts = colors.map(color => ({ color, palette: colorToPaletteIndex(color, 'ansi256'), truecolor: colorToPaletteIndex(color, 'truecolor') }));
const lines = values => values.map(value => JSON.stringify(value)).join(',\n');
writeFileSync(resolve(import.meta.dir, '../tests/fixtures/palette.json'), `{"cells":[\n${lines(cells)}\n],"starts":[\n${lines(starts)}\n]}\n`);
console.log(`${cells.length} colors, ${starts.length} starts`);
