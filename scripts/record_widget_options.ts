// Records what the keys of each widget do on the original ccstatusline's screen
// with the widgets of a line, and what that screen says of the widget, for
// widget_options.rs to compare this port against.
//
// Starts from items with what the screen's editors ask for, and goes on from
// what the keys make of them, up to MAX_ITEMS a widget. Of the keys that open an
// editor, only that they are there.
//
// Usage: bun scripts/record_widget_options.ts <directory of ccstatusline's source, with its dependencies>
import { writeFileSync } from 'node:fs';
import { resolve } from 'node:path';

const source = process.argv[2];
if (!source)
    throw new Error('usage: bun scripts/record_widget_options.ts <source directory>');

// First, as what it imports needs it in turn
await import(resolve(source, 'src/utils/widgets.ts'));
const { WIDGET_MANIFEST } = await import(resolve(source, 'src/utils/widget-manifest.ts'));
const { cycleNumberStyle, getNumberFormatKeybind, getNumberFormatModifierText } = await import(resolve(source, 'src/utils/number-format.ts'));
const { getEnabledHideStates, getHideKeybind, getHideModifierText, setEnabledHideStates } = await import(resolve(source, 'src/widgets/shared/hideable.ts'));
const { getLabelKeybind, getLabelModifierText } = await import(resolve(source, 'src/widgets/shared/raw-or-labeled.ts'));

const MAX_ITEMS = 40;
const EDITED = [
    { rawValue: true },
    { rawValue: true, metadata: { label: 'L ' } },
    { rawValue: true, metadata: { format: 'icon-text', nerdFont: 'true' } },
    { metadata: { label: 'a "b" é' } },
    { maxWidth: 8, timeout: 1000 },
    { maxWidth: 0, timeout: 250 },
    { numberFormat: { style: 'compact', decimals: 3 } },
    { numberFormat: { style: 'precise' } },
    { metadata: { segments: '2', windowSeconds: '60', ttlSeconds: '90' } },
    { metadata: { segments: 'x', windowSeconds: '9999', ttlSeconds: '7200' } },
    { metadata: { display: 'progress', invert: 'true', cursor: 'true', compact: 'true', absolute: 'true' } },
    { metadata: { display: 'slider', compact: 'true', absolute: 'true', hour12: 'true' } },
    { metadata: { absolute: 'true', weekday: 'true', timezone: 'Asia/Tokyo', locale: 'ja-JP' } },
    { metadata: { mode: 'list', listLimit: '3', levelColors: 'true' } },
    { metadata: { linkToGitHub: 'true', linkToCursor: 'true' } },
    { metadata: { url: ' https://example.com/a/long/path/to/a/page ', text: ' Docs ' } },
    { metadata: { url: 'https://example.com' } },
    { metadata: { hide: 'zero, no-git,unknown' } },
    { customText: 'Rust', customSymbol: '★', commandPath: 'echo a command that is long' }
];

const cases = [];
for (const { type, create } of WIDGET_MANIFEST) {
    const widget = create();
    const states = widget.getHideableStates?.() ?? [];
    const seen = new Set();
    const items = [];
    const add = (item) => {
        // The order of the keys doesn't matter
        const key = JSON.stringify([Object.entries({ ...item, metadata: Object.entries(item.metadata ?? {}).sort() }).sort()]);
        if (!seen.has(key) && items.length < MAX_ITEMS) {
            seen.add(key);
            items.push(item);
        }
    };
    add({ type });
    for (const edited of EDITED)
        add({ type, ...edited });
    // Grows while it is walked
    for (const item of items) {
        const { displayText, modifierText } = widget.getEditorDisplay(item);
        const shown = [
            displayText,
            modifierText,
            widget.supportsNumberFormat?.() ? getNumberFormatModifierText(item) : undefined,
            getHideModifierText(item, states),
            !item.rawValue && widget.getLabelPrefix?.(item) !== undefined ? getLabelModifierText(item) : undefined
        ].filter(Boolean).join(' ');

        const keys = [];
        const after = {};
        for (const { key, label, action } of widget.getCustomKeybinds?.(item) ?? []) {
            keys.push(label);
            const changed = widget.handleEditorAction?.(action, item);
            if (!changed)
                continue;
            after[key] = changed;
            add(changed);
        }
        if (widget.supportsNumberFormat?.()) {
            const { key, label } = getNumberFormatKeybind();
            keys.push(label);
            after[key] = cycleNumberStyle(item);
            add(after[key]);
        }
        if (states.length > 0)
            keys.push(getHideKeybind().label);
        const label = item.rawValue ? undefined : widget.getLabelPrefix?.(item);
        if (label !== undefined)
            keys.push(getLabelKeybind().label);
        const enabled = getEnabledHideStates(item, states);
        const hidden = states.map(({ key }) => setEnabledHideStates(
            item, states, enabled.includes(key) ? enabled.filter(other => other !== key) : [...enabled, key]
        ));
        hidden.forEach(add);
        cases.push({ item, shown, label, keys, after, hidden });
    }
}
const lines = cases.map(entry => JSON.stringify(entry)).join(',\n');
writeFileSync(resolve(import.meta.dir, '../tests/fixtures/widget_options.json'), `[\n${lines}\n]\n`);
console.log(`${cases.length} items of ${WIDGET_MANIFEST.length} widgets, ${cases.reduce((sum, { after }) => sum + Object.keys(after).length, 0)} key presses`);
