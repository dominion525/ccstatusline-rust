// Writes src/time-zones.txt: the names of time zones that Node's Intl takes, and
// the abbreviations it has for them. Usage: node scripts/record_time_zones.mjs
//
// The first line holds the locales, the next ones the abbreviations in each, and
// those after an empty line the zones. A zone has the UTC offsets, in minutes, at
// which it has an abbreviation, with the number of its line. Without one, the
// name is made of the offset. "ACT=Australia/Darwin" is a name that only ICU knows.

import fs from 'node:fs';
import path from 'node:path';

const LOCALES = ['en-US'];
const ZONEINFO = '/usr/share/zoneinfo';

const isZone = (name) => {
    try {
        return Boolean(new Intl.DateTimeFormat('en-US', { timeZone: name }));
    } catch {
        return false;
    }
};
const files = fs.readdirSync(ZONEINFO, { recursive: true })
    .filter(name => fs.statSync(path.join(ZONEINFO, name)).isFile() && isZone(name));
const letters = [...'ABCDEFGHIJKLMNOPQRSTUVWXYZ'];
const short = letters.flatMap(a => letters.flatMap(b => letters.map(c => a + b + c)))
    .filter(name => !files.includes(name) && isZone(name));

const part = (formatter, type, date) => formatter.formatToParts(date).find(part => part.type === type)?.value;
const year = new Date().getUTCFullYear();
const dates = Array.from({ length: 24 }, (_, month) => new Date(Date.UTC(year, month, 15, 3, 5)));
const abbreviations = [];
const zones = [...files, ...short].sort().map((timeZone) => {
    const fields = ['year', 'month', 'day', 'hour', 'minute'];
    const clock = new Intl.DateTimeFormat('en-US', {
        timeZone, hourCycle: 'h23', year: 'numeric', month: 'numeric', day: 'numeric', hour: 'numeric', minute: 'numeric'
    });
    const formatters = LOCALES.map(locale => new Intl.DateTimeFormat(locale, { timeZone, hour: 'numeric', timeZoneName: 'short' }));
    const offsets = new Map();
    for (const date of dates) {
        const [y, m, d, h, min] = fields.map(field => Number(part(clock, field, date)));
        const offset = (Date.UTC(y, m - 1, d, h, min) - date.getTime()) / 60_000;
        // One with a number is made of the offset
        const names = formatters.map(formatter => part(formatter, 'timeZoneName', date)).map(name => (/\p{Nd}/u.test(name) ? '' : name));
        if (names.every(name => name === '')) {
            continue;
        }
        const line = names.join('|');
        if (!abbreviations.includes(line)) {
            abbreviations.push(line);
        }
        offsets.set(offset, abbreviations.indexOf(line));
    }
    const target = files.includes(timeZone) ? '' : `=${clock.resolvedOptions().timeZone}`;
    return [timeZone + target, ...[...offsets].map(([offset, index]) => `${offset}:${index}`)].join(' ');
});
const output = [LOCALES.join('|'), ...abbreviations, '', ...zones].join('\n') + '\n';
fs.writeFileSync(new URL('../src/time-zones.txt', import.meta.url), output);
console.log(`Node ${process.version}, ICU ${process.versions.icu}, tz ${process.versions.tz}: ${zones.length} zones, ${abbreviations.length} abbreviations`);
