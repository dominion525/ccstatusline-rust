// Records what the original ccstatusline shows for each widget in the preview
// of its configuration screen, for src/preview.rs to compare this port against.
//
// The options are those that the widget's own keys on that screen set, from none
// up to MAX_ITEMS combinations, and some that its editors ask for.
//
// Usage: TZ=UTC bun scripts/record_previews.ts <directory of ccstatusline's source, with its dependencies>
import { writeFileSync } from 'node:fs';
import { resolve } from 'node:path';

const source = process.argv[2];
if (!source || process.env.TZ !== 'UTC')
    throw new Error('usage: TZ=UTC bun scripts/record_previews.ts <source directory>');

// First, as what it imports needs it in turn
await import(resolve(source, 'src/utils/widgets.ts'));
const { WIDGET_MANIFEST } = await import(resolve(source, 'src/utils/widget-manifest.ts'));
const { DEFAULT_SETTINGS } = await import(resolve(source, 'src/types/Settings.ts'));

const MAX_ITEMS = 60;
const TERMINAL_WIDTH = 120;
const EDITED = [
    { rawValue: true },
    { character: '★' },
    { character: '' },
    { maxWidth: 8 },
    { numberFormat: { style: 'compact' } },
    { numberFormat: { style: 'precise', decimals: 3 } },
    { metadata: { label: 'L ' } },
    { metadata: { segments: '2' } },
    { metadata: { absolute: 'true', timezone: 'Asia/Tokyo', locale: 'ja-JP' } },
    { metadata: { windowSeconds: '60' } }
];

const cases = [];
for (const { type, create } of WIDGET_MANIFEST) {
    const widget = create();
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
    add({ id: '1', type });
    for (const edited of EDITED)
        add({ id: '1', type, ...edited });
    const hideable = (widget.getHideableStates?.() ?? []).map(state => state.key).join(',');
    if (hideable)
        add({ id: '1', type, metadata: { hide: hideable } });
    // Grows while it is walked
    for (const item of items) {
        for (const { action } of widget.getCustomKeybinds?.(item) ?? []) {
            const changed = widget.handleEditorAction?.(action, item);
            if (changed)
                add(changed);
        }
    }
    for (const item of items) {
        const context = { isPreview: true, terminalWidth: TERMINAL_WIDTH };
        const { id, ...rest } = item;
        cases.push({ item: rest, text: widget.render(item, context, DEFAULT_SETTINGS) });
    }
}
const lines = cases.map(entry => JSON.stringify(entry)).join(',\n');
writeFileSync(resolve(import.meta.dir, '../tests/fixtures/previews.json'), `[\n${lines}\n]\n`);
console.log(`${cases.length} previews of ${WIDGET_MANIFEST.length} widgets`);
