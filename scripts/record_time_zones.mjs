// Writes src/time-zones.txt: how Node's Intl writes times in the locales that
// ccstatusline offers, and the time zones it takes.
// Usage: node scripts/record_time_zones.mjs
//
// Empty lines divide it into three parts:
// 1. The locales, as described at the fields of Locale in src/time_zone.rs.
// 2. The abbreviations of zones, in the order of the locales. An empty one is made
//    of the offset.
// 3. The zones. Each has the UTC offsets, in minutes, at which it has an
//    abbreviation, with the number of its line. "US/Eastern=America/New_York" is an
//    old name, which some systems, such as Ubuntu, leave out. "ACT~Australia/Darwin"
//    is one that only ICU knows.

import fs from 'node:fs';
import path from 'node:path';

const LOCALES = [
    'en-US', 'en-CA', 'en-GB', 'fr-FR', 'fr-CA', 'de-DE', 'es-ES', 'es-MX', 'ja-JP', 'ko-KR',
    'zh-CN', 'zh-TW', 'pt-BR', 'it-IT', 'nl-NL', 'sv-SE', 'pl-PL', 'ru-RU', 'hi-IN', 'ar-SA'
];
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

const readFields = name => fs.readFileSync(path.join(ZONEINFO, name), 'utf8').split('\n').map(line => line.split(/\s+/));
const current = new Set(readFields('zone.tab').map(fields => fields[2]));
const links = new Map(readFields('tzdata.zi').filter(([type]) => type === 'L').map(([, target, name]) => [name, target]));
// macOS still has them as zones of their own
for (const [name, target] of [['CST6CDT', 'Chicago'], ['EST5EDT', 'New_York'], ['MST7MDT', 'Denver'], ['PST8PDT', 'Los_Angeles']]) {
    links.set(name, `America/${target}`);
}
const currentName = name => (links.has(name) && !current.has(name) ? currentName(links.get(name)) : name);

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
    const isFile = files.includes(timeZone);
    const target = currentName(isFile ? timeZone : clock.resolvedOptions().timeZone);
    return [target === timeZone ? timeZone : `${timeZone}${isFile ? '=' : '~'}${target}`, ...[...offsets].map(([offset, index]) => `${offset}:${index}`)].join(' ');
});

const same = (values) => {
    const [value, ...others] = new Set(values);
    if (others.length > 0) {
        throw new Error(`not the same: ${value} ${others}`);
    }
    return value;
};
const locales = LOCALES.map((locale) => {
    const read = (type, timeZone, date, options = {}) => part(new Intl.DateTimeFormat(locale, {
        calendar: 'gregory', timeZone, hour: '2-digit', minute: '2-digit', hour12: true, timeZoneName: 'short', ...options
    }), type, date);
    const hours = Array.from({ length: 24 }, (_, hour) => new Date(Date.UTC(year, 6, 1, hour, 5)));
    const zero = read('hour', 'UTC', hours[0], { hour12: false })[0];
    const digits = text => text.replace(/\p{Nd}/gu, digit => String(digit.codePointAt(0) - zero.codePointAt(0)));
    // The first of 2023 was a Sunday
    const weekdays = [1, 2, 3, 4, 5, 6, 7].map(day => same([true, false].map(hour12 => (
        read('weekday', 'UTC', new Date(Date.UTC(2023, 0, day)), { hour12, weekday: 'short' })
    ))));
    // As ccstatusline changes them
    const period = dates => same(dates.map(date => read('dayPeriod', 'UTC', date).replace(/\.\s*/g, '').toUpperCase()));
    const midnight = Number(digits(read('hour', 'UTC', hours[0])));
    const offset = (zone, end) => {
        const name = digits(read('timeZoneName', zone, hours[0]));
        if (!name.endsWith(end)) {
            throw new Error(`${locale} ${name}`);
        }
        return name.slice(0, name.length - end.length);
    };
    const prefixes = ['+', '-'].map(sign => same([offset(`${sign}09:00`, '9'), offset(`${sign}09:30`, '9:30')]));
    same([prefixes[0], offset('Atlantic/Azores', '0')]);
    return [locale, zero, ...weekdays, period(hours.slice(0, 12)), period(hours.slice(12)), midnight, ...prefixes, offset('+00:00', '')].join('\t');
});
const output = [...locales, '', ...abbreviations, '', ...zones].join('\n') + '\n';
fs.writeFileSync(new URL('../src/time-zones.txt', import.meta.url), output);
console.log(`Node ${process.version}, ICU ${process.versions.icu}, tz ${process.versions.tz}: ${zones.length} zones, ${abbreviations.length} abbreviations`);
