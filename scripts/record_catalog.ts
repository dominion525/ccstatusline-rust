// Records what the original ccstatusline says about its widgets where one is
// chosen, which the configuration screen shows, and the order in which a search
// there finds them, for catalog.rs to compare this port against. Also the time
// zones and locales to choose from, with searches for choice_list.rs.
//
// Usage: TZ=UTC bun scripts/record_catalog.ts <directory of ccstatusline's source, with its dependencies>
import { writeFileSync } from 'node:fs';
import { resolve } from 'node:path';

const source = process.argv[2];
if (!source)
    throw new Error('usage: bun scripts/record_catalog.ts <source directory>');

const { filterWidgetCatalog, getMatchSegments, getWidget, getWidgetCatalog } = await import(resolve(source, 'src/utils/widgets.ts'));
const { getTimezoneOptions, filterTimezoneOptions, getTimezoneMatchSegments } = await import(resolve(source, 'src/utils/timezones.ts'));
const { getLocaleOptions, filterLocaleOptions, getLocaleMatchSegments } = await import(resolve(source, 'src/utils/locales.ts'));
const { DEFAULT_SETTINGS } = await import(resolve(source, 'src/types/Settings.ts'));

const catalog = getWidgetCatalog({ ...DEFAULT_SETTINGS, defaultSeparator: undefined });
// How the search orders those that match equally well
const sorted = [...catalog].sort((a, b) => a.displayName.localeCompare(b.displayName) || a.type.localeCompare(b.type));
// The editor gets the symbols to edit as a property
const glyphs = (widget, type) => {
    const { slots } = widget?.renderEditor?.({ widget: { id: '1', type }, action: 'edit-symbol-override' })?.props ?? {};
    return (slots ?? []).map(({ id, label, defaultSymbol }) => ({ id, label, default: defaultSymbol }));
};
const entries = catalog.map(entry => ({
    type: entry.type,
    name: entry.displayName,
    category: entry.category,
    description: entry.description,
    rank: sorted.indexOf(entry),
    supportsRawValue: getWidget(entry.type)?.supportsRawValue() ?? false,
    supportsNumberFormat: getWidget(entry.type)?.supportsNumberFormat?.() ?? false,
    label: getWidget(entry.type)?.getLabelPrefix?.({ id: '1', type: entry.type }),
    glyphs: glyphs(getWidget(entry.type), entry.type),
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
const marked = (name, query, segments = getMatchSegments) => segments(name, query).map(({ text, matched }) => matched ? `[${text}]` : text).join('');
const searches = [...queries].map((query) => {
    const found = filterWidgetCatalog(catalog, 'All', query);
    return { query, found: found.map(entry => catalog.indexOf(entry)), marked: found.slice(0, 4).map(entry => marked(entry.displayName, query)) };
});

// This port has only the locales that the original lists, so none that is typed or the system's
const locales = getLocaleOptions().filter(({ description }) => description !== 'Current system locale');
const timezones = getTimezoneOptions();
const choiceSearches = [
    ['timezone', timezones, filterTimezoneOptions, getTimezoneMatchSegments,
        ['', 'tok', 'tokyo', 'asia', 'ny', 'new york', 'new_york', 'utc', 'local', 'system', 'u', 'gmt', 'eur par', 'a/l', 'aa', 'iana', 'z', 'default', 'q', 'sao', 'zzz']],
    ['locale', locales, filterLocaleOptions, getLocaleMatchSegments,
        ['', 'ja', 'en', 'uk', 'ca', 'fr', 'japan', 'nihongo', 'default', 'us', 'chinese', 'zh', 'br', 'e', 'united', 'c s', 'zzz']]
].flatMap(([kind, options, filter, segments, queries]) => queries.map((query) => {
    const found = filter(options, query).filter(({ description }) => description !== 'Custom locale');
    return { kind, query, count: found.length, found: found.slice(0, 12).map(({ value }) => value), marked: found.slice(0, 4).map(({ displayName }) => marked(displayName, query, segments)) };
}));

const write = (path, values) => {
    const lines = values.map(value => JSON.stringify(value)).join(',\n');
    writeFileSync(resolve(import.meta.dir, '..', path), `[\n${lines}\n]\n`);
};
write('src/bin/ccstatusline-rust-config/catalog.json', entries);
write('src/bin/ccstatusline-rust-config/time-zones.json', timezones.slice(2).map(({ value }) => value));
write('src/bin/ccstatusline-rust-config/locales.json', locales.map(({ value, description, searchText }) => ({ value, description, keywords: searchText })));
write('tests/fixtures/searches.json', searches);
write('tests/fixtures/choice_searches.json', choiceSearches);
console.log(`${entries.length} widgets, ${searches.length} searches, ${searches.filter(({ found }) => found.length === 0).length} of them without a match`);
