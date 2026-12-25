// Records what the original ccstatusline says about its widgets where one is
// chosen, which the configuration screen shows, and the order in which a search
// there finds them, for picker.rs to compare this port against.
//
// Usage: bun scripts/record_catalog.ts <directory of ccstatusline's source, with its dependencies>
import { writeFileSync } from 'node:fs';
import { resolve } from 'node:path';

const source = process.argv[2];
if (!source)
    throw new Error('usage: bun scripts/record_catalog.ts <source directory>');

const { filterWidgetCatalog, getMatchSegments, getWidget, getWidgetCatalog } = await import(resolve(source, 'src/utils/widgets.ts'));
const { DEFAULT_SETTINGS } = await import(resolve(source, 'src/types/Settings.ts'));

const catalog = getWidgetCatalog({ ...DEFAULT_SETTINGS, defaultSeparator: undefined });
// How the search orders those that match equally well
const sorted = [...catalog].sort((a, b) => a.displayName.localeCompare(b.displayName) || a.type.localeCompare(b.type));
const entries = catalog.map(entry => ({
    type: entry.type,
    name: entry.displayName,
    category: entry.category,
    description: entry.description,
    rank: sorted.indexOf(entry),
    supportsRawValue: getWidget(entry.type)?.supportsRawValue() ?? false,
    supportsNumberFormat: getWidget(entry.type)?.supportsNumberFormat?.() ?? false,
    hasLabel: getWidget(entry.type)?.getLabelPrefix?.({ id: '1', type: entry.type }) !== undefined,
    hideable: getWidget(entry.type)?.getHideableStates?.() ?? []
}));

const letters = [...'abcdefghijklmnopqrstuvwxyz'];
const queries = new Set([...letters, ...letters.flatMap(a => letters.map(b => a + b)), ' ', '%', '-', '5', ' Git ', 'zzz']);
for (const { type, displayName, description } of catalog) {
    queries.add(type);
    queries.add(displayName);
    queries.add(displayName.slice(1, 5));
    queries.add(displayName.split(' ').map(word => word[0]).join(''));
    // Letters that are apart
    queries.add([...displayName].filter((_, index) => index % 3 === 0).join(''));
    queries.add([...description].filter((_, index) => index % 7 === 0).join(''));
    queries.add(description.split(' ').slice(1, 3).join(' '));
}
const marked = (name, query) => getMatchSegments(name, query).map(({ text, matched }) => matched ? `[${text}]` : text).join('');
const searches = [...queries].map((query) => {
    const found = filterWidgetCatalog(catalog, 'All', query);
    return { query, found: found.map(entry => catalog.indexOf(entry)), marked: found.slice(0, 4).map(entry => marked(entry.displayName, query)) };
});

const write = (path, values) => {
    const lines = values.map(value => JSON.stringify(value)).join(',\n');
    writeFileSync(resolve(import.meta.dir, '..', path), `[\n${lines}\n]\n`);
};
write('src/bin/ccstatusline-rust-config/catalog.json', entries);
write('tests/fixtures/searches.json', searches);
console.log(`${entries.length} widgets, ${searches.length} searches, ${searches.filter(({ found }) => found.length === 0).length} of them without a match`);
