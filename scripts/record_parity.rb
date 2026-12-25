# Records what the original ccstatusline prints for each case below, for
# tests/parity.rs to compare this port against byte for byte.
#
# {root} in an input or an output stands for the directory that tests/fixtures/repositories.sh
# fills. A transcript is written to {home}/transcript.jsonl for its case, and a case with jj: true runs with that script's stand-in for jj.
# One with jj: 'installed' runs jj itself, of which the script sets fixed IDs, and any
# other has none.
#
# In an input or a transcript, "{now+60}" with its quotes stands for the time a
# minute from now in seconds since the Unix epoch, and {iso-60} for the time a
# minute ago in ISO 8601. {day-60} is the date of that, in UTC.
#
# files: are written to the case's home directory, {home}, with an age in
# seconds. {sha16:text} and {sha8:text} stand for the start of the text's
# SHA-256, which names the files and keychain items of a config directory.
#
# The original never gets to real credentials or the network here: its `security`
# is a stand-in that finds nothing or runs the case's security: script, and its
# proxy a closed port. gh, glab and ssh are stand-ins that fail.
#
# Usage: ruby scripts/record_parity.rb <path to ccstatusline's dist/ccstatusline.js>
require 'digest'
require 'etc'
require 'fileutils'
require 'json'
require 'open3'
require 'time'
require 'tmpdir'

DIST = File.expand_path(ARGV.fetch(0) { abort "usage: ruby #{$PROGRAM_NAME} <dist/ccstatusline.js>" })
OUTPUT = File.expand_path('../tests/fixtures/parity.json', __dir__)
REPOSITORIES = File.expand_path('../tests/fixtures/repositories.sh', __dir__)

STATUS = { model: { id: 'claude-opus-4-6[1m]', display_name: 'Opus 4.6 (1M context)' }, version: '2.1.80' }.freeze
COLORS = %w[black red green yellow blue magenta cyan white].flat_map { [_1, "bright#{_1.capitalize}"] }
BACKGROUNDS = COLORS.map { "bg#{_1[0].upcase}#{_1[1..]}" }

def model(**options) = { type: 'model', **options }
def version(**options) = { type: 'version', **options }
def branch(**options) = { type: 'git-branch', **options }
def tokens(**options) = { type: 'tokens-input', **options }
def weekly(display = nil, **options) = { type: 'weekly-usage', metadata: { display: }.compact, **options }
def sep(character = nil, **options) = { type: 'separator', character:, **options }.compact
# A widget no version knows, which renders nothing
def empty = { type: 'renders-nothing' }

# The hash that ends a keychain service, which differs with the home directory
SERVICE_HASH = /(?<=Claude Code-credentials-)\h{8}(?!\h)/

CASES = []
def at_run_time(text, root, home)
  now = Time.now
  text.gsub('{root}', root).gsub('{home}', home)
      .gsub(/\{sha(8|16):([^}]*)\}/) { Digest::SHA256.hexdigest($2)[0, $1.to_i] }
      .gsub(/"\{now([+-]\d+)\}"/) { (now.to_i + $1.to_i).to_s }
      .gsub(/\{day([+-]\d+)\}/) { (now + $1.to_i).utc.strftime('%F') }
      .gsub(/\{iso([+-]\d+)\}/) { (now + $1.to_i).utc.iso8601(3) }
      # Most of a second later, so that starting up doesn't change how many
      # whole seconds are left
      .gsub(/"\{until([+-]\d+)\}"/) { format('%.3f', now.to_r + $1.to_i + 0.9r) }
      .gsub(/\{utc([+-]\d+)\}/) { (now + $1.to_i + 0.9r).utc.iso8601(3) }
end

def add(name, lines, input: STATUS, jj: false, transcript: nil, files: nil, env: nil, security: nil, tools: nil, args: nil, **settings)
  lines = lines.map { |line| line.each_with_index.map { |item, i| { id: i.to_s, **item } } }
  CASES << { name:, settings: { version: 4, lines:, **settings }, input: input.is_a?(String) ? input : JSON.generate(input), jj:, transcript:, files:, env:, security:, tools:, args: }.compact
end

def file(content, age = 0) = { content: content.is_a?(String) ? content : JSON.generate(content), age: }

add_power = lambda do |name, lines, columns: nil, settings: {}, input: STATUS, **powerline|
  add "powerline #{name}", lines, input:, env: ({ 'COLUMNS' => columns.to_s } if columns), powerline: { enabled: true, **powerline }, **settings
end

BASIC = [[model, sep, version]].freeze

# Input
add 'defaults', BASIC
add 'model as string', BASIC, input: { model: 'Claude Opus 4.6 (1M context)', version: '1' }
add 'model id only', BASIC, input: { model: { id: 'claude-opus-4-6[1m]' } }
add 'empty display name', BASIC, input: { model: { id: 'x', display_name: '' }, version: '1' }
add 'nested parentheses', BASIC, input: { model: 'A (b) c (d)' }
add 'parenthesis not at the end', BASIC, input: { model: 'A (b) c' }
add 'closing parenthesis only', BASIC, input: { model: 'A)' }
add 'only a parenthetical', [[model(rawValue: true)], [version]], input: { model: '(x)', version: '1' }
add 'parenthetical after a wide space', BASIC, input: { model: "A\u3000(b)" }
add 'non-ASCII name', BASIC, input: { model: '日本語モデル 🚀', version: '1' }
add 'version null', BASIC, input: { model: 'A', version: nil }
add 'nothing to show', BASIC, input: {}
add 'repeated key', BASIC, input: '{"model":"A","model":"B","version":"1"}'
add 'model null', BASIC, input: { model: nil }
add 'model id null', BASIC, input: { model: { id: nil, display_name: 'A' } }
add 'model number', BASIC, input: { model: 1 }
add 'version number', BASIC, input: { model: 'A', version: 1 }
add 'array input', BASIC, input: '[]'
add 'broken JSON', BASIC, input: '{'
add 'blank input', BASIC, input: " \n"

# Lines and separators
add 'several lines', [[model], [], [version], [empty]]
add 'leading and trailing separators', [[sep, model, sep]]
add 'separator run', [[model, sep, sep('-'), version]]
add 'separator after an empty widget', [[model, empty, sep, version]]
add 'visible separator owns the boundary', [[model, sep, empty, sep('-'), version]]
add 'spacing separator is replaced', [[model, sep(' '), empty, sep, version]]
add 'spacing separators are replaced by the first of a run', [[model, sep(' '), sep(' '), empty, sep, sep(' '), version]]
add 'spacing separator kept without replacement', [[model, sep(' '), empty, version]]
[' ', ',', '-', '|', ' :: ', ''].each { |c| add "separator #{c.inspect}", [[model, sep(c), version]] }
add 'default separator', [[model, version, model]], defaultSeparator: '|'
add 'default separator with explicit separator', BASIC, defaultSeparator: ','
add 'empty default separator', BASIC, defaultSeparator: ''

# Widget options
add 'raw values', [[model(rawValue: true), sep, version(rawValue: true)]]
add 'minimalist mode', BASIC, minimalistMode: true
add 'label override', [[model(metadata: { label: 'M ' }), sep, version(metadata: { label: 'x' })]]
add 'bold and dim', [[model(bold: true), sep(bold: true, dim: true), version(dim: true)]]
add 'dim false', [[model(dim: false, merge: false)]]
add 'global bold', BASIC, globalBold: true

# Padding
%w[both left right].each do |side|
  add "padding #{side}", BASIC, defaultPadding: ' ', defaultPaddingSide: side
  add "padding #{side} with background", [[model(backgroundColor: 'bgBlue'), sep, version]], defaultPadding: '  ', defaultPaddingSide: side
end

# Separator colors and overrides
add 'separator with its own color', [[model, sep(color: 'red', backgroundColor: 'bgWhite'), version]], inheritSeparatorColors: true
styled = [[model(color: 'red', backgroundColor: 'bgWhite', bold: true, dim: true), sep, version, sep, model]]
add 'separator inherits', styled, inheritSeparatorColors: true
add 'default separator inherits', styled, inheritSeparatorColors: true, defaultSeparator: '-'
add 'separator does not inherit', styled
add 'overrides', styled, overrideForegroundColor: 'green', overrideBackgroundColor: 'bgBlack', defaultPadding: ' ', defaultSeparator: '|'
add 'foreground override', styled, overrideForegroundColor: 'hex:123456', defaultPadding: ' ', defaultSeparator: '|'
add 'override none', styled, overrideForegroundColor: 'none', overrideBackgroundColor: 'none', defaultPadding: ' ', defaultSeparator: '|'
add 'empty colors', [[model(color: '', backgroundColor: ''), sep(color: ''), version(color: '')]], inheritSeparatorColors: true, defaultPadding: ' '

# Colors at every level
custom = %w[ansi256:0 ansi256:255 ansi256:256 ansi256:-1 ansi256:x ansi256:12x
            hex:000000 hex:FFFFFF hex:7f8081 hex:5F87af hex:12345 hex:GGGGGG hex:808080 hex:1c1c1c unknown bgUnknown bg bgred]
(0..3).each do |level|
  add "colors at level #{level}", (COLORS + BACKGROUNDS + custom).map { |c| [model(color: c), version(backgroundColor: c)] }, colorLevel: level
  add "layout at level #{level}", styled, colorLevel: level, defaultPadding: ' '
end

# Halves of a surrogate pair, which JavaScript leaves when it cuts an emoji
{
  'high surrogate in an unused key' => '{"model":"A","x":"\ud83d"}',
  'low surrogate in an unused key' => '{"model":"A","x":"\ude00"}',
  'surrogate in a key' => '{"model":"A","\ud83d":1}',
  'high surrogate before text' => '{"model":"A\ud83dbc"}',
  'high surrogate before an escape' => '{"model":"A\ud83d\nc"}',
  'high surrogate before another character' => '{"model":"A\ud83d\u0041c"}',
  'high surrogate before a pair' => '{"model":"A\ud83d\ud83d\ude00c"}',
  'surrogates in the wrong order' => '{"model":"A\ude00\ud83dc"}'
}.each { |name, input| add name, BASIC, input: }

# Control sequences and icons
add 'control sequences in a name', BASIC, input: { model: "a\e]52;c;AAAA\ab\e[2Jc\td\re\u009b2Jf", version: "\e[31m1\e[39m" }
add 'name with nothing left to show', BASIC, input: { model: "\e[2J\a", version: '1' }
add 'hyperlink in a name', BASIC, input: { model: "\e]8;;https://example.com/\u009ctext\e]8;;\a", version: '1' }
add 'invisible name', [[model(rawValue: true)]], input: { model: "\e[31m \e[39m" }
add 'escape before a character outside the BMP', BASIC, input: { model: "a\e🚀b" }
add 'control sequences in a separator', [[model, sep("\t\e[2J:\n"), version]]
add 'icons', [[model(metadata: { label: "\uE0A0 " }), sep("\uE0B0 "), version]]
add 'icon before a space in another element', [[model, sep("\u{F0001}"), version]], defaultPadding: ' '

# Git
%w[main main/sub worktree unborn slash tagged other detached outside missing main/malformed planted/repo.git/refs].each do |directory|
  add "git-branch in #{directory}", [[branch]], input: { cwd: "{root}/#{directory}" }
end
add 'git-branch in a colocated jj repository', [[branch]], input: { cwd: '{root}/colocated' }, jj: true
add 'git-branch hidden in a colocated jj repository', [[branch(metadata: { hide: 'no-git' })]], input: { cwd: '{root}/colocated' }, jj: true
add 'git-branch in a git repository under a jj workspace', [[branch]], input: { cwd: '{root}/detached' }, jj: true
add 'git-branch without jj in a colocated repository', [[branch]], input: { cwd: '{root}/colocated' }
in_main = { cwd: '{root}/main', version: '1' }
outside = { cwd: '{root}/outside', version: '1' }
add 'git-branch raw', [[branch(rawValue: true), sep, version]], input: in_main
add 'git-branch minimalist', [[branch, sep, version]], input: in_main, minimalistMode: true
add 'git-branch minimalist outside a repository', [[branch, sep, version]], input: outside, minimalistMode: true
add 'git-branch hidden outside a repository', [[branch(metadata: { hide: 'no-git' }), sep, version]], input: outside
add 'git-branch with an icon', [[branch(character: "\uE0A0"), sep, version]], input: in_main
add 'git-branch without a symbol', [[branch(character: '')]], input: in_main
add 'git-branch styled', [[branch(color: 'red', bold: true), sep, branch]], input: in_main, defaultPadding: ' '
add 'git-branch without caching', [[branch]], input: in_main, gitCacheTtlSeconds: 0
add 'workspace directories', [[branch]], input: { cwd: ' ', workspace: { current_dir: '{root}/detached', project_dir: '{root}/main' } }
add 'workspace project directory', [[branch]], input: { workspace: { project_dir: '{root}/main' } }
add 'workspace null', [[branch, version]], input: { cwd: '{root}/main', workspace: nil }
add 'cwd null', BASIC, input: { model: 'A', cwd: nil }
add 'workspace directory null', BASIC, input: { model: 'A', workspace: { current_dir: nil } }
add 'workspace array', BASIC, input: { model: 'A', workspace: [] }
add 'model array', BASIC, input: { model: [], version: '1' }

# Tokens
TRANSCRIPT = { transcript_path: '{home}/transcript.jsonl', context_window: { total_input_tokens: 1111 } }.freeze
def record(tokens, id: nil, **message)
  JSON.generate({ message: { id:, usage: { input_tokens: tokens } }.compact.merge(message) })
end
def add_tokens(name, *records, **options)
  add "tokens-input #{name}", [[tokens(**options)]], input: TRANSCRIPT, transcript: records.join("\n")
end
[0, 999, 1000, 1250, 1350, 2500, 999_499, 999_500, 999_949, 999_950, 1_250_000, 1.5].each do |count|
  formats = [nil, { style: 'precise' }, { style: 'compact' }, { style: 'whole' }, { decimals: 0 }, { decimals: 3 }, { style: 'compact', decimals: 2 }]
  add "tokens-input #{count} in every format", formats.map { |f| [tokens(**{ numberFormat: f }.compact)] }, input: TRANSCRIPT, transcript: record(count)
end
add 'tokens-input global format', [[tokens(numberFormat: { style: 'compact' })]], input: TRANSCRIPT, transcript: record(2500), numberFormat: { token: { style: 'whole' }, cost: { decimals: 4 } }
add_tokens 'raw', record(5), rawValue: true
add_tokens 'label', record(5), metadata: { label: 'T ' }
add_tokens 'zero hidden', record(0), metadata: { hide: 'zero' }
add_tokens 'empty transcript', ''
add_tokens 'split response', record(5, id: 'a', stop_reason: 'tool_use'), record(7, id: 'b', stop_reason: 'end_turn'), record(5, id: 'a', stop_reason: 'end_turn')
add_tokens 'unfinished responses', record(5, stop_reason: nil), record(6, stop_reason: 'end_turn'), record(7, stop_reason: nil), record(8, stop_reason: nil)
add_tokens 'stop reasons start late', record(5), record(6, stop_reason: 'end_turn'), record(7)
['', false, 0, [], {}].each { |reason| add_tokens "stop reason #{reason.inspect}", record(5, stop_reason: reason) }
['', 1, {}].each { |id| add_tokens "id #{id.inspect}", record(5, id:), record(5, id:) }
[nil, 0, 1, '', 'x', [], true, { input_tokens: '5' }, { input_tokens: -5 }, { input_tokens: nil }].each do |usage|
  add_tokens "usage #{usage.inspect}", record(5), JSON.generate(message: { usage:, stop_reason: nil })
end
{
  'repeated message' => '{"message":1,"message":{"usage":{"input_tokens":5}}}',
  'repeated usage' => '{"message":{"usage":1,"usage":{"input_tokens":5}}}',
  'array record' => '[{"usage":{"input_tokens":5}}]',
  'array message' => '{"message":["a",null,{"input_tokens":5}],"x":"usage"}',
  'text message' => '{"message":"usage","x":"usage"}',
  'escaped keys' => '{"\u006dessage":{"\u0075sage":{"input_tokens":5}}}',
  'surrogate halves' => '{"\ud83d":"\ud83d","message":{"id":"\ud83d","usage":{"input_tokens":5}}}',
  'large number' => '{"x":1e999,"message":{"usage":{"input_tokens":5}}}',
  'deep nesting' => %({"x":#{'[' * 200}#{']' * 200},"message":{"usage":{"input_tokens":5}}}),
  'trailing text' => '{"message":{"usage":{"input_tokens":5}}} x',
  'cut record' => '{"message":{"usage":{"input_tokens":5}}'
}.each { |name, line| add_tokens name, line, record(100) }
add_tokens 'line endings', "\uFEFF#{record(1)}\r", '', "\uFEFF#{record(10)}", "#{record(100)}\r#{record(100)}", record(1000), ''
['', '{root}/nonexistent', '{root}', nil].each do |path|
  add "tokens-input transcript path #{path.inspect}", [[tokens, version]], input: { **TRANSCRIPT, transcript_path: path, version: '1' }
end
[0, -5, 1234, '1234', ' 1.25e3 ', '0x10', '5.', '', ' ', 'x', 'Infinity', 'inf', true, nil].each do |count|
  add "tokens-input total #{count.inspect} in the status", [[tokens, version]], input: { context_window: { total_input_tokens: count }, version: '1' }
end
[nil, [], {}, 1].each do |window|
  add "tokens-input context window #{window.inspect}", [[tokens, version]], input: { context_window: window, version: '1' }
end

# The other token counts
all_tokens = ->(**options) { %w[input output cached total].map { |kind| [{ type: "tokens-#{kind}", **options }] } }
use = ->(input, output, read, creation, **message) { JSON.generate(message: { usage: { input_tokens: input, output_tokens: output, cache_read_input_tokens: read, cache_creation_input_tokens: creation } }.merge(message)) }
both_totals = { **TRANSCRIPT, context_window: { total_input_tokens: 1111, total_output_tokens: 2222 } }
{
  'one response' => [use.(1200, 3400, 500, 60)],
  'no tokens' => [use.(0, 0, 0, 0)],
  'large counts' => [use.(1_234_567, 89_012, 45_678_901, 2_345_678)],
  'a split response' => [use.(5, 10, 20, 30, id: 'a', stop_reason: 'tool_use'), use.(5, 40, 20, 30, id: 'a', stop_reason: 'end_turn'), use.(1, 2, 3, 4, id: 'b', stop_reason: 'end_turn')],
  'an unfinished response' => [use.(5, 10, 20, 30, stop_reason: 'end_turn'), use.(100, 200, 300, 400, stop_reason: nil)],
  'malformed counts' => [use.('5', -10, nil, 30.5)]
}.each do |name, records|
  [{}, { rawValue: true }, { numberFormat: { style: 'compact' } }, { metadata: { hide: 'zero', label: 'T ' } }].each do |options|
    add "every token count of #{name} #{options.keys.join}", all_tokens.(**options), input: both_totals, transcript: records.join("\n")
  end
end
[2222, 0, -5, '7', nil, 'x', true].each do |count|
  add "every token count with output #{count.inspect} in the status", all_tokens.() + all_tokens.(metadata: { hide: 'zero' }), input: { context_window: { total_input_tokens: 1111, total_output_tokens: count } }
end
add 'every token count of a missing transcript', all_tokens.(), input: { **both_totals, transcript_path: '/nonexistent' }

# How much of the prompt came from the cache
caches = lambda do |options = {}, **metadata|
  %w[hit-rate read write].flat_map { |kind| [{}, { cacheScopeSession: 'true' }].map { |scope| [{ type: "cache-#{kind}", metadata: { **metadata, **scope }, **options }] } }
end
turn = ->(input, creation, read) { { context_window: { current_usage: { input_tokens: input, output_tokens: 9, cache_creation_input_tokens: creation, cache_read_input_tokens: read } } } }
in_transcript = { transcript_path: '{home}/transcript.jsonl' }
[[500, 2000, 8000], [0, 0, 0], [500, 0, 0], [500, 2000, 0], [0, 0, 7], [1, 1, 99_999], [12_345, 678_901, 23_456_789], [1.5, 2.5, 0.5], [-5, -5, 10], ['500', '2e3', ' 8000 ']].each do |counts|
  add "cache tokens of #{counts.inspect}", caches.() + caches.(hide: 'empty'), input: { **turn.(*counts), **in_transcript }, transcript: use.(counts[0], 9, counts[2], counts[1])
end
[{ rawValue: true }, { numberFormat: { style: 'compact' } }, { numberFormat: { style: 'whole' } }, { numberFormat: { decimals: 3 } }].each do |options|
  add "cache tokens with #{JSON.generate(options)}", caches.(options), input: { **turn.(500, 2000, 8000), **in_transcript }, transcript: use.(1000, 9, 6000, 4000)
end
add 'cache tokens with a label', caches.(label: 'C '), input: { **turn.(500, 2000, 8000), **in_transcript }, transcript: use.(1000, 9, 6000, 4000)
add 'cache tokens in the global formats', caches.(), input: turn.(500, 2000, 8000), numberFormat: { token: { style: 'compact' }, percent: { style: 'whole' } }
add 'cache tokens with other values of the scope', [['false', 'TRUE', ''].map { |scope| { type: 'cache-read', metadata: { cacheScopeSession: scope } } }], input: { **turn.(500, 2000, 8000), **in_transcript }, transcript: use.(1000, 9, 6000, 4000)
add 'cache tokens of several responses', caches.(), input: in_transcript, transcript: [use.(5, 10, 20, 30, id: 'a', stop_reason: 'end_turn'), use.(5, 10, 20, 30, id: 'a', stop_reason: 'end_turn'), use.(100, 1, 2000, 3, id: 'b', stop_reason: 'end_turn')].join("\n")
[{}, { context_window: nil }, { context_window: {} }, { context_window: { current_usage: 5000 } }, { context_window: { current_usage: nil } }, { context_window: { current_usage: {} } }, { context_window: { current_usage: [] } }, { transcript_path: '/nonexistent' }, { transcript_path: '' }].each do |status|
  add "cache tokens of the status #{JSON.generate(status)}", [*caches.(), *caches.(hide: 'empty'), [version]], input: { **status, version: '1' }
end

# The cache misses that Claude Code reports
misses = %w[cache-misses last-cache-miss cache-miss-tokens]
miss_lines = misses.flat_map { |type| [[{ type: }], [{ type:, metadata: { hide: 'zero' } }]] }
missed = { requests: 14, misses: 2, miss_recache_tokens: 310_200, last_miss_at: '{now-210}', last_miss_cause: { causes: ['tools_changed'], tools_added: 2, tools_removed: 0 } }
add_misses = ->(name, cache, lines = [*miss_lines, [version]]) { add "cache misses #{name}", lines, input: { prompt_cache: cache, version: '1' } }
add_misses.('reported', { warm: true, caching_observed: true, ttl: '1h', expires_at: '{now+3000}', expected_rebuilds: 1, hit_ratio: 0.91, cache_write_tokens: 352_000, miss_causes: { tools_changed: 2 }, recache_tokens_if_cold: 45_000, **missed })
[{ rawValue: true }, { metadata: { label: 'M ' } }, { numberFormat: { style: 'compact' } }, { numberFormat: { style: 'whole' } }, { numberFormat: { decimals: 3 } }].each do |options|
  add_misses.("with #{JSON.generate(options)}", missed, misses.map { |type| [{ type:, **options }] })
end
add_misses.('without any', { requests: 6, misses: 0, miss_recache_tokens: 0, last_miss_at: nil, last_miss_cause: nil })
[nil, {}, [], 5, 'x', { misses: 2 }, { requests: 14 }, { miss_recache_tokens: 5 }, { misses: '2', requests: ' 14 ' }, { misses: 2, requests: 'many' }, { misses: 'x', requests: 14, miss_recache_tokens: 7 }, { misses: true }, { misses: [], miss_recache_tokens: {} },
 { misses: 0.5, requests: 1.25 }, { misses: -1, requests: -2, miss_recache_tokens: -1500 }, { misses: 0 }, { misses: 0, miss_recache_tokens: 9 }].each { |cache| add_misses.("of #{JSON.generate(cache)}", cache) }
[-60, 30, 90, 3630, 7320, 90_030, 180_090].each { |age| add_misses.("#{age} seconds ago", { last_miss_at: "{now#{format('%+d', -age)}}" }, [[{ type: 'last-cache-miss' }]]) }
['x', true].each { |time| add_misses.("at #{time.inspect}", { last_miss_at: time }) }
[nil, [], {}, 5, 'tools_changed', { causes: [] }, { causes: nil }, { causes: 'tools_changed' }, { causes: ['tools_changed', 5] }, { causes: ['tools_changed'] }, { causes: ['tools_changed'], tools_added: 1, tools_removed: 3 }, { causes: ['tools_changed'], tools_added: 0, tools_removed: 3 },
 { causes: ['tools_changed'], tools_added: -1, tools_removed: '2.5' }, { causes: ['tools_changed'], tools_added: 'x', tools_removed: nil }, { causes: ['system_prompt_changed'] }, { causes: ['system_prompt_changed'], system_char_delta: 120 }, { causes: ['system_prompt_changed'], system_char_delta: -120.5 },
 { causes: ['system_prompt_changed'], system_char_delta: 0 }, { causes: %w[ttl_expired_5m system_prompt_changed likely_server_side ttl_expired_1h], tools_added: 5 }, { causes: ['ttl_expired_', 'ttl_expired', 'a__b', '', '日本_語', "ttl_expired_a\nb"] }].each do |cause|
  add_misses.("caused by #{JSON.generate(cause)}", { last_miss_at: '{now-30}', last_miss_cause: cause }, [[{ type: 'last-cache-miss' }]])
end

# What Claude Code tells of the session and its modes
told = ->(name, lines, **input) { add name, [*lines, [version]], input: { **input, version: '1' } }
shown = ->(type, *options) { [{}, { rawValue: true }, { metadata: { label: 'L ' } }, *options].map { |o| [{ type:, **o }] } }
styles = shown.('output-style', { metadata: { hide: 'default-value' } })
['Explanatory', 'default', 'Default', '', ' ', "a\e[2Jb", '日本語', nil, 1].each { |name| told.("output-style #{name.inspect}", styles, output_style: { name: }) }
[nil, {}, [], 'x', { x: 1 }].each { |style| told.("output-style of #{style.inspect}", styles, output_style: style) }
['abc-123', '', ' ', "a\nb", nil, 1].each { |id| told.("claude-session-id #{id.inspect}", shown.('claude-session-id'), session_id: id) }
vim = [{}, { nerdFont: 'true' }].flat_map { |font| [nil, 'icon-dash-letter', 'icon-letter', 'icon', 'letter', 'word', 'other', ''].map { |format| [{ type: 'vim-mode', metadata: { format:, **font }.compact }] } }
['NORMAL', 'INSERT', 'COMMAND', 'normal', 'VISUAL LINE', '', '😀x', 'é', ' '].each { |mode| told.("vim-mode #{mode.inspect}", vim + shown.('vim-mode'), vim: { mode: }) }
[nil, {}, [], 'NORMAL', { mode: nil }, { mode: 1 }].each { |mode| told.("vim-mode of #{mode.inspect}", vim.first(1), vim: mode) }
fast = [{}, { rawValue: true }].flat_map { |raw| [{}, { nerdFont: 'true' }].flat_map { |font| [nil, 'icon-text', 'icon', 'text', 'word', 'other'].map { |format| [{ type: 'fast-mode', metadata: { format:, **font }.compact, **raw }] } } }
[true, false, nil, 'true', 1, {}].each { |mode| told.("fast-mode #{mode.inspect}", [*fast, [{ type: 'fast-mode', metadata: { hide: 'off' } }]], fast_mode: mode) }
windows = shown.('context-window', { numberFormat: { style: 'compact' } }, { numberFormat: { style: 'whole' } }, { numberFormat: { decimals: 2 } })
[200_000, 1_000_000, 123_456, 1, 0, -5, nil, '300000'].each { |size| told.("context-window of #{size.inspect}", windows, context_window: { context_window_size: size }) }
['claude-opus-4-1[1m]', 'claude-sonnet-4-5', { id: 'claude-x[500k]' }, { display_name: 'Opus (1M context)' }].each { |name| told.("context-window for #{name.inspect}", windows, model: name) }
told.('context-window without anything', windows)
{ 'CCSTATUSLINE_CONTEXT_WINDOW_SIZE' => '1.5M', 'CCSTATUSLINE_CONTEXT_SIZE_FALLBACK' => '64000' }.each { |key, value| add "context-window with #{key}", windows, input: {}, env: { key => value } }
rates = shown.('session-cost-rate', { metadata: { clockTime: 'true' } }, { metadata: { clockTime: 'false' } }, { numberFormat: { style: 'compact' } }, { numberFormat: { style: 'whole' } }, { numberFormat: { decimals: 4 } })
[[2.5, 7_200_000, 1_800_000], [0.1, 59_999, 59_999.9], [0.1, 60_000, 60_000], [0, 90_000, 90_000], [-1, 90_000, 90_000], [1234.5, 90_000_000, 61_000], [2.5, nil, nil], [nil, 90_000, 90_000], [1, -90_000, -90_000], ['1.5', '90000', '1e5']].each do |usd, ms, api_ms|
  told.("session-cost-rate of #{[usd, ms, api_ms].inspect}", rates, cost: { total_cost_usd: usd, total_duration_ms: ms, total_api_duration_ms: api_ms }.compact)
end
[nil, {}, { total_cost_usd: 1, total_api_duration_ms: nil }].each { |c| told.("session-cost-rate with a cost of #{c.inspect}", rates, cost: c) }
modes = shown.('worktree-mode', { character: 'W' }, { character: '' }, { character: '', rawValue: true })
in_worktree = [*modes, *%w[worktree-name worktree-branch worktree-original-branch].map { |type| [{ type:, rawValue: true, metadata: { label: 'L ' } }] }]
[nil, {}, [], 1, { name: 'n', path: '/p', branch: 'b', original_cwd: '/o', original_branch: 'main' }, { branch: '' }, { branch: nil }, { original_branch: "a\e[2Jb" }, { original_branch: 1 }].each { |w| told.("worktree of #{w.inspect}", in_worktree, worktree: w) }
told.('worktree without one', in_worktree)

# What Claude Code's settings files tell
project = { cwd: '{home}/project', version: '1' }
layers = { user: '.claude/settings.json', user_local: '.claude/settings.local.json', project: 'project/.claude/settings.json', project_local: 'project/.claude/settings.local.json' }
settings = ->(**contents) { contents.to_h { |layer, content| [layers.fetch(layer, layer.to_s), file(content.is_a?(String) ? content : JSON.generate(content))] } }
formats = ->(type, names) { [{}, { rawValue: true }].flat_map { |raw| [{}, { nerdFont: 'true' }].flat_map { |font| [nil, *names].map { |format| [{ type:, metadata: { format:, **font }.compact, **raw }] } } } }
features = { 'voice' => formats.('voice-status', %w[icon icon-text text word other]), 'sandbox' => formats.('sandbox-status', %w[glyph text word other]) }
both_features = features.keys.map { |key| [{ type: "#{key}-status" }] } + [[version]]
state_of = ->(on) { features.keys.to_h { |key| [key, { enabled: on }] } }
on_layer, off_layer = state_of.(true), state_of.(false)
[[true, on_layer], [false, off_layer]].each { |on, layer| features.each { |key, lines| add "#{key}-status #{on}", [*lines, [{ type: "#{key}-status", metadata: { label: 'L ' } }]], input: project, files: settings.(user: layer) } }
add 'features without settings', both_features, input: project
{
  'user local' => { user: off_layer, user_local: on_layer }, 'project' => { user: off_layer, user_local: off_layer, project: on_layer }, 'project local' => { user: off_layer, project: off_layer, project_local: on_layer },
  'user below others without them' => { user: on_layer, user_local: {}, project: { voice: {}, sandbox: nil }, project_local: '{ x' }, 'project alone' => { project: on_layer }, 'malformed' => { user: '{ x' }, 'null' => { user: 'null' }, 'an array' => { user: '[]' },
  'a byte order mark' => { user: "\u{feff}#{JSON.generate(on_layer)}" }
}.each { |name, files| add "features of #{name}", both_features, input: project, files: settings.(**files) }
[nil, true, 'on', [], {}, { enabled: nil }, { enabled: 'true' }, { enabled: 1 }, { mode: 'hold', enabled: true }].each { |value| add "features with #{JSON.generate(value)}", both_features, input: project, files: settings.(user: on_layer, project: { voice: value, sandbox: value }) }
[{ workspace: { project_dir: '{home}/project', current_dir: '/x' }, cwd: '/x' }, { workspace: { project_dir: ' ', current_dir: '{home}/project' } }, { workspace: { current_dir: '{home}/project' }, cwd: '/x' }, { cwd: '{home}/project/sub' }, { cwd: '{home}/x/../project/.' }, { cwd: '{home}/project/.claude/settings.json' }].each do |input|
  add "features in #{JSON.generate(input)}", both_features, input: { **input, version: '1' }, files: settings.(project: on_layer)
end
add 'features of a configured directory', both_features, input: project, files: settings.('other/settings.json': on_layer), env: { 'CLAUDE_CONFIG_DIR' => '{home}/other' }
add 'features of a configured file', both_features, input: project, files: settings.(user: on_layer, other: 'x'), env: { 'CLAUDE_CONFIG_DIR' => '{home}/other' }
remote = [*formats.('remote-control-status', %w[icon icon-text text word label-check label-mark other]), *%w[icon icon-text word label-check label-mark].flat_map { |format| [{ symbolOn: '+', symbolOff: '' }, { symbolOn: "\u{f05aa}", symbolOff: '📡' }, { label: 'RC: ' }, { label: '' }].map { |options| [{ type: 'remote-control-status', metadata: { format:, nerdFont: 'true', **options } }] } }]
manifest = ->(*manifests) { settings.(**manifests.each_with_index.to_h { |content, i| [:".claude/sessions/#{i}.json", content] }) }
[{ sessionId: 's', bridgeSessionId: 'b' }, { sessionId: 's', bridgeSessionId: nil }].each { |m| add "remote-control-status of #{JSON.generate(m)}", [*remote, [version]], input: { session_id: 's', version: '1' }, files: manifest.(m) }
add_remote = ->(name, files, id = 's') { add "remote-control-status #{name}", [[{ type: 'remote-control-status' }], [version]], input: { session_id: id, version: '1' }, files: }
[[{ sessionId: 's' }], [{ sessionId: 's', bridgeSessionId: '' }], [{ sessionId: 's', bridgeSessionId: 5 }], [{ sessionId: 's', bridgeSessionId: 5 }, { sessionId: 's', bridgeSessionId: 'b' }], [{ sessionId: 's' }, { sessionId: 's', bridgeSessionId: 'b' }], [{ sessionId: 's', bridgeSessionId: 'b' }, { sessionId: 's' }],
 [{ sessionId: 5 }, '{ x', 'null', '[]', { sessionId: 's', bridgeSessionId: 'b' }], [{ sessionId: 'other', bridgeSessionId: 'b' }], []].each { |ms| add_remote.("among #{JSON.generate(ms)}", manifest.(*ms)) }
add_remote.('of an empty id', manifest.({ sessionId: '', bridgeSessionId: 'b' }), '')
add_remote.('in a file without the extension', settings.('.claude/sessions/1.txt': { sessionId: 's', bridgeSessionId: 'b' }))
usable = [{}, { rawValue: true }, { metadata: { label: 'L ' } }, { metadata: { inverse: 'true' } }, *%w[slider slider-only line progress].map { |display| { metadata: { display: } } }, { numberFormat: { style: 'whole' } }].map { |o| [{ type: 'context-percentage-usable', **o }] }
filled = ->(count, size) { { context_window: { context_window_size: size, current_usage: count, used_percentage: 3 }, **project } }
[[0, 200_000], [96_000, 200_000], [160_000, 200_000], [250_000, 200_000], [42_000, 1_000_000], [1, 1]].each { |count, size| add "context-percentage-usable of #{count}/#{size}", usable, input: filled.(count, size) }
add 'context-percentage-usable without a count', [*usable.first(1), [version]], input: project
add 'context-percentage-usable of a transcript', usable, input: { transcript_path: '{home}/transcript.jsonl', model: 'x[1m]', **project }, transcript: use.(1000, 9, 41_000, 0, stop_reason: 'end_turn').sub('{', '{"timestamp":"2026-01-01T10:00:00Z",')
compact = ->(name, count: 96_000, size: 1_000_000, files: {}, env: nil) { add "context-percentage-usable with #{name}", usable.first(1), input: filled.(count, size), files: settings.(**files), env: }
[{ autoCompactEnabled: false }, { autoCompactWindow: 200_000 }, { autoCompactEnabled: true, autoCompactWindow: 300_000 }, { autoCompactWindow: 99_999 }, { autoCompactWindow: 1_000_001 }, { autoCompactWindow: 200_000.5 }, { autoCompactWindow: '200000' }, { autoCompactEnabled: 'false', autoCompactWindow: 400_000 }].each do |config|
  compact.(JSON.generate(config), files: { user: config })
  compact.("#{JSON.generate(config)} below the project's", files: { user: config, project: { autoCompactWindow: 500_000 }, project_local: { autoCompactEnabled: true } })
end
compact.('a window above the size', size: 200_000, files: { user: { autoCompactWindow: 500_000 } })
compact.('the older setting', files: { '.claude.json': { autoCompactEnabled: false } })
compact.('the older setting below a newer', files: { '.claude.json': { autoCompactEnabled: false }, user: { autoCompactEnabled: true } })
compact.('the older setting in a configured directory', files: { 'other/.claude.json': { autoCompactEnabled: false } }, env: { 'CLAUDE_CONFIG_DIR' => '{home}/other' })
compact.('the older setting beside a configured directory', files: { '.claude.json': { autoCompactEnabled: false }, 'other/x': '' }, env: { 'CLAUDE_CONFIG_DIR' => '{home}/other' })
%w[DISABLE_AUTO_COMPACT DISABLE_COMPACT].product(['1', ' TRUE ', 'yes', 'On', '0', 'false', '', 'x1']).each { |key, value| compact.("#{key}=#{value.inspect}", env: { key => value }) }
['200000', '200k', ' 1.5M ', '50000', '5', '0', '', 'x', '1_50_000', '150000.6', '9m', '-5'].each { |value| compact.("a window of #{value.inspect}", files: { user: { autoCompactWindow: 700_000 } }, env: { 'CLAUDE_CODE_AUTO_COMPACT_WINDOW' => value }) }
['60', '80', '95', '100', '101', '1', '0.5', '0', '', 'x', '6_0', ' 50 ', '0x20', '1e1', '-5', '33.3'].each { |value| compact.("a percentage of #{value.inspect}", env: { 'CLAUDE_AUTOCOMPACT_PCT_OVERRIDE' => value }) }

# Thinking effort
effort = ->(**options) { { type: 'thinking-effort', **options.slice(:color, :rawValue, :bold, :dim, :backgroundColor, :merge), metadata: options.except(:color, :rawValue, :bold, :dim, :backgroundColor, :merge).transform_keys(&:to_s) } }
chosen = ->(*outputs) { outputs.map { |o| JSON.generate(message: { content: "<local-command-stdout>#{o}</local-command-stdout>" }) + "\n" }.join }
add_effort = lambda do |name, input: {}, transcript: nil, setting: nil|
  add "thinking-effort of #{name}", [[effort.()], [effort.(rawValue: true, brackets: '[]')], [version]], input: { version: '1', **input, **(transcript ? { transcript_path: '{home}/transcript.jsonl' } : {}) }, transcript:, files: ({ '.claude/settings.json' => file(setting) } if setting)
end
[*%w[low medium high xhigh max xHIGH super-max x 1 -- a- a_b], '', ' high', 'a' * 20, 'a' * 21, 'ı1', "\u212A1", nil].each { |level| add_effort.("status #{level.inspect}", input: { effort: { level: } }, transcript: chosen.('Set effort level to low'), setting: { effortLevel: 'max' }) }
[nil, {}, { other: 1 }, { level: 1 }, { level: [] }, [], 'high'].each { |value| add_effort.("status effort #{value.inspect}", input: { effort: value }, transcript: chosen.('Set effort level to low')) }
opus = "Set model to \e[1mopus (default)\e[22m"
["#{opus} with \e[1mhigh\e[22m effort", "#{opus} with xHigh effort", opus, "#{opus} with a b effort", "#{opus} with  effort", 'Set model to with max effort', "#{opus} with low effort and more", "#{opus} with low effort with new-one EFFORT", 'Set model to x WITH low effort', "Set model to a\nb with low effort", 'Set effort level to medium', 'Set effort level to max (this session only): x', 'Set effort level to high-', 'Set effort level to high_x', 'Set effort level to a-b_c', 'Set effort level to !', "Set effort level to \e[1mlow\e[22m", "\e[2mSet effort level to low", 'Set effort level to ', 'set effort level to low', ' Set effort level to low'].each do |output|
  add_effort.("output #{output.inspect}", transcript: chosen.('Set effort level to medium', output), setting: { effortLevel: 'max' })
end
{
  'commands with spaces around' => JSON.generate(message: { content: "\n <local-command-stdout>Set effort level to low</local-command-stdout> \n" }), 'commands with text before' => JSON.generate(message: { content: 'x <local-command-stdout>Set effort level to low</local-command-stdout>' }),
  'an escaped command' => chosen.('Set effort level to low').gsub('<', '\u003c').gsub('S', '\u0053'), 'a list' => JSON.generate(message: { content: [{ type: 'text', text: '<local-command-stdout>Set effort level to low</local-command-stdout>' }] }),
  'a broken line' => chosen.('Set effort level to low') + '{"message":{"content":"<local-command-stdout>Set effort level to max', 'colors around' => chosen.("\e[1mSet effort level to low").sub('<local', '\u001b[1m<local')
}.each { |name, transcript| add_effort.(name, transcript:, setting: { effortLevel: 'max' }) }
['high', 'xHigh', 'super', 'x', 5, nil, []].each { |value| add_effort.("setting #{value.inspect}", setting: { effortLevel: value }) }
add_effort.('a broken setting', setting: '{ x')
add_effort.('a missing transcript', input: { transcript_path: '/nonexistent' }, setting: { effortLevel: 'low' })
orange = { levelColors: 'true' }
custom = { 'levelColor.xhigh': 'hex:112233', 'levelColor.max': 'gradient:FF0000-0000FF', 'levelColor.low': 'nope', 'levelColor.high': '' }
styled = [orange, { levelColors: 'false' }, { brackets: '()' }, { brackets: '<>', **orange }, { brackets: '{}', bracketColor: 'widget', **orange }, { brackets: '(]' }, { brackets: '()', **orange, **custom }, { label: '', **orange }, { label: "\e[31mT\e[39m (x) ", **orange }, { rawValue: true, brackets: '[]', **orange }]
styled += [{ color: 'cyan' }, { color: '' }, { color: 'nope' }, { color: 'gradient:FF0000-0000FF' }, { bold: true }, { dim: true }, { dim: 'parens' }, { dim: 'parens', bold: true, color: 'gradient:FF0000-0000FF' }, { backgroundColor: 'bgBlue' }].flat_map { |o| [{ brackets: '()', **orange, **o }, { brackets: '()', bracketColor: 'widget', **orange, **o }] }
rows = [*styled.map { |o| [effort.(**o)] }, [effort.(brackets: '()', **orange), sep, version, sep, effort.(**orange, merge: true), effort.(rawValue: true, **orange)]]
%w[low medium high xhigh max new].each do |level|
  input = { version: '1', effort: { level: } }
  (0..3).each { |color| add "thinking-effort styles of #{level} at level #{color}", rows, input:, colorLevel: color }
end
input = { version: '1', effort: { level: 'xhigh' } }
[['override', { overrideForegroundColor: 'red' }], ['no override', { overrideForegroundColor: 'none' }], ['gradient override', { overrideForegroundColor: 'gradient:FF0000-0000FF' }], ['unknown override', { overrideForegroundColor: 'gradient:x' }], ['background override', { overrideBackgroundColor: 'bgRed', globalBold: true }], ['padding and separators', { defaultPadding: ' ', defaultSeparator: '|', inheritSeparatorColors: true }], ['minimalist mode', { minimalistMode: true }]].each do |name, settings|
  [1, 2, 3].each do |color|
    add "thinking-effort styles with #{name} at level #{color}", rows, input:, colorLevel: color, **settings
    add_power.("thinking-effort with #{name} at level #{color}", rows, input:, settings: { colorLevel: color, **settings }, theme: 'nord-aurora')
  end
end
(0..3).each { |color| [nil, 'nord-aurora'].each { |theme| add_power.("thinking-effort at level #{color} with theme #{theme.inspect}", rows, input:, settings: { colorLevel: color }, **{ theme: }.compact) } }

# The session's name and its compactions
in_transcript = { version: '1', transcript_path: '{home}/transcript.jsonl' }
titled = ->(name, *records) { add "session-name #{name}", [[{ type: 'session-name' }], [{ type: 'session-name', rawValue: true }], [{ type: 'session-name', metadata: { label: 'S ' } }], [version]], input: in_transcript, transcript: records.map { |r| (r.is_a?(String) ? r : JSON.generate(r)) + "\n" }.join }
custom_title = ->(customTitle) { { type: 'custom-title', customTitle: } }
ai_title = ->(aiTitle) { { type: 'ai-title', aiTitle: } }
{
  'of the user' => [custom_title.('mine')], 'of the user, twice' => [custom_title.('old'), custom_title.('new')], 'of Claude Code' => [ai_title.('old'), ai_title.('new')], 'of both' => [custom_title.('mine'), ai_title.('automatic')], 'of both, the user last' => [ai_title.('automatic'), custom_title.('mine')],
  'emptied' => [custom_title.('mine'), custom_title.('')], 'emptied after a title' => [ai_title.('automatic'), custom_title.('')], 'of another type' => [custom_title.(5), ai_title.(['x'])], 'swapped' => [{ type: 'custom-title', aiTitle: 'x' }, { type: 'ai-title', customTitle: 'x' }], 'of spaces' => [custom_title.(' ')],
  'with codes' => [custom_title.("a\e[31mb\e[2J\tc\nd")], 'in Japanese' => [custom_title.('修正 🎉')], 'escaped' => ['{"type":"custom\u002dtitle","customTitle":"x"}'], 'beside broken lines' => ['{ x', custom_title.('mine'), '{"type":"custom-title","customTitle":"cut', 'null', '[]', ''], 'missing' => [{ type: 'user' }]
}.each { |name, records| titled.(name, *records) }
[nil, '', '/nonexistent', '{home}'].each { |path| add "session-name in #{path.inspect}", [[{ type: 'session-name' }], [{ type: 'compaction-counter' }], [version]], input: { version: '1', transcript_path: path }.compact }
counters = [{}, *%w[icon-space-number text-and-number number icon-number].flat_map { |format| [{ format: }, { format:, nerdFont: 'true' }] }, { showTriggers: 'true' }, { showReclaimed: 'true' }, { showTriggers: 'true', showReclaimed: 'true', format: 'number' }, { showReclaimed: 'true', symbolReclaimed: 'X' }, { showReclaimed: 'true', symbolReclaimed: '' }, *%w[count auto manual unknown reclaimed other].map { |metric| { metric:, format: 'number', showTriggers: 'true' } }]
counters = [*counters, *counters.map { |o| { **o, hide: 'zero' } }].map { |metadata| [{ type: 'compaction-counter', metadata: }] } + [[{ type: 'compaction-counter', rawValue: true, metadata: { metric: 'reclaimed' }, numberFormat: { style: 'whole' } }], [version]]
boundary = ->(trigger = nil, pre = nil, post = nil, **other) { { type: 'system', subtype: 'compact_boundary', compactMetadata: { trigger:, preTokens: pre, postTokens: post }.compact, **other } }
{
  'none' => [], 'an automatic one' => [boundary.('auto', 170_000, 20_000)], 'all kinds' => [boundary.('auto', 170_000, 20_000), boundary.('auto', 1_000_000, 5), boundary.('manual', 50_000.5, 100), boundary.(), boundary.('AUTO')], 'manual ones' => [boundary.('manual')] * 2,
  'one that grew' => [boundary.('auto', 5, 10), boundary.('auto', 10, 5)], 'other types of numbers' => [boundary.('auto', '100', 5), boundary.('auto', 100), boundary.('auto', nil, 5), boundary.(5, true, 1)], 'sidechains' => [boundary.('auto', 9, 1, isSidechain: true), boundary.('auto', 9, 1, isSidechain: 'true')],
  'other records' => [{ type: 'user', subtype: 'compact_boundary' }, { type: 'system', subtype: 'x', text: 'compact_boundary' }, 'compact_boundary', boundary.('auto', compactMetadata: nil), boundary.('auto', compactMetadata: 'x'), boundary.('auto', compactMetadata: ['auto'])]
}.each do |name, records|
  transcript = records.map { |r| JSON.generate(r) + "\n" }.join
  add "compaction-counter of #{name}", counters, input: in_transcript, transcript: transcript
  add "compaction-counter of #{name} beside a speed", [*counters.first(1), [{ type: 'total-speed', metadata: { windowSeconds: '60' } }], [{ type: 'tokens-total' }]], input: in_transcript, transcript: transcript
end

# The skills that hooks log
skill_log = ->(*lines, id: 's') { { ".cache/ccstatusline/skills/skills-#{id}.jsonl" => file(lines.map { |l| l.is_a?(String) ? l : JSON.generate(l) }.join("\n")) } }
used = ->(skill, session_id = 's') { { timestamp: '2026-01-01T00:00:00.000Z', session_id:, skill:, source: 'PreToolUse' } }
skill_items = [{}, { mode: 'count' }, { mode: 'list' }, *%w[1 2 0 -1 2x x].map { |listLimit| { mode: 'list', listLimit: } }, { mode: 'other', label: 'L ' }].flat_map { |m| [{ metadata: m }, { metadata: m, rawValue: true }, { metadata: { **m, hide: 'empty' } }] }.map { |o| [{ type: 'skills', **o }] } + [[version]]
{
  'none' => {}, 'one' => skill_log.(used.('commit')), 'several' => skill_log.(*%w[a b a c b].map(&used), ''), 'an empty log' => skill_log.(''), 'empty names' => skill_log.(used.('a'), used.('')), 'only empty names' => skill_log.(used.('')),
  'broken lines' => skill_log.('{ x', used.('a'), 'null', '5', ' ', used.(5), used.('b', nil), { skill: 'c' }, used.('d', 'other'), "#{JSON.generate(used.('e'))}\r"), 'another session' => skill_log.(used.('a'), id: 'other'), 'names with codes' => skill_log.(used.("a\e[31mb\nc"))
}.each { |name, files| add "skills with #{name}", skill_items, input: { version: '1', session_id: 's' }, files: }
[nil, '', 'x/../skills-s', 's ', 'é'].each { |id| add "skills of the session #{id.inspect}", [[{ type: 'skills' }], [version]], input: { version: '1', session_id: id }.compact, files: skill_log.(used.('a')) }
prompt = ->(prompt, **other) { { session_id: 's', hook_event_name: 'UserPromptSubmit', prompt:, **other } }
tool = ->(skill, **other) { { session_id: 's', hook_event_name: 'PreToolUse', tool_name: 'Skill', tool_input: { skill: }, **other } }
[tool.('commit'), tool.("plugin:修正 \"q\"\n\u2028\u007f"), tool.(''), tool.(nil), tool.('x', tool_name: 'Bash'), tool.('x', tool_input: nil), *['/x', '/a_b:c-1 more', "/x\ny", "/x\u3000", '/x/y', '/', ' /x', 'x', '/é', '', nil].map(&prompt), prompt.('/x', session_id: '../x'), prompt.('/x', session_id: ''), prompt.('/x', session_id: nil), prompt.('/x', hook_event_name: 'Stop'), prompt.('/x', version: '1'), { session_id: 's', version: '1' }, '{ x', 'null', '[]', ''].each do |input|
  [['--hook'], nil].each { |args| add "hook#{' without the option' unless args} of #{input.inspect}", [[version]], input:, args: }
end
[%w[--version], %w[--hook --version], %w[--version --config], %w[-v], %w[--version=1]].each { |args| add "options #{args.join(' ')}", [[version]], args: }
add 'hook of a session with a log', [[version]], input: prompt.('/x'), args: ['--hook'], files: skill_log.(used.('a'), '')

# The current directory and the terminal's width
cwd_items = [{}, { rawValue: true }, { character: '📁' }, { character: '' }, { character: 'D', rawValue: true }].map { |o| [{ type: 'current-working-dir', **o }] }
cwd_items += [{ label: 'L ' }, { abbreviateHome: 'true' }, { fishStyle: 'true' }, { fishStyle: 'true', segments: '1', abbreviateHome: 'true' }, *%w[1 2 3 0 -1 2x x].flat_map { |segments| [{ segments: }, { segments:, abbreviateHome: 'true' }] }, *%w[file vscode cursor zed other].flat_map { |linkTo| [{ linkTo: }, { linkTo:, segments: '1' }] }].map { |metadata| [{ type: 'current-working-dir', metadata: }] }
['/', '//', '/a', '/a/', '/a//b///c/', '/var/.config/.x/./..a/app', 'relative/path/to', '~/a/b/c', '~', '.', ' ', '', 'C:', 'c:\\', 'C:\\Users\\bob\\my app', 'C:/Users/bob/app', '\\\\Server\\share\\dir\\app', '\\\\server', '\\\\', '\\\\\\x\\y', '//server/share/dir/app', '///x/y/z', '//a\\b/c', '\\\\server#fragment\\share', '\\\\localhost\\a', '\\\\user@host\\a', '\\\\host:80\\a', '\\\\ホスト\\a', '\\\\[::1]\\a', '\\\\C:\\a', '\\\\127.1\\a', '\\\\a b\\c', '/a\\b/c\\d/e',
 "/x/y #?%&=+;:@!'()*~[]{}|^`\"<>/z", "/x/a\e[31mb\e]8;;http://x\a/z\tq", '/x/日本語/修正 🎉/z', "/a/e\u0301te\u0301/👩‍💻x/🇯🇵🇺🇸x/🇯x/カ\u3099ス/\uff76\uff9e\uff7d/\u1100\u1161\u11a8\u1103\u1169/각\u11a8x/👍🏽x/✏️x/1️⃣x/\u0e01\u0e34\u0e19/x\u200cy/\u0e19\u0e49\u0e33x/x\u200dy/\u0301x/z"].each do |cwd|
  add "current-working-dir of #{cwd.inspect}", [*cwd_items, [version]], input: { version: '1', cwd: }
end
# Only with what hides the home directory, which is another one in every run
in_home = cwd_items.select { |(item)| item[:metadata]&.values_at(:abbreviateHome, :fishStyle)&.any? }
['{home}', '{home}/', '{home}/Documents/Projects/app', '{home}\\Documents\\app'].each do |cwd|
  add "current-working-dir of #{cwd.inspect}", [*in_home, [version]], input: { version: '1', cwd: }
end
add 'current-working-dir without one', [*cwd_items.first(1), [version]], input: { version: '1', workspace: { current_dir: '/x' } }
add 'current-working-dir cut', [[{ type: 'current-working-dir', metadata: { linkTo: 'file' } }, version]], input: { version: '1', cwd: '/var/www/site/of/mine' }, env: { 'COLUMNS' => '20' }
widths = [[{ type: 'terminal-width' }], [{ type: 'terminal-width', rawValue: true }], [{ type: 'terminal-width', metadata: { label: 'W ' } }]]
[{ 'COLUMNS' => '80' }, { 'COLUMNS' => '80', 'CCSTATUSLINE_WIDTH' => '100' }, { 'COLUMNS' => '80', 'CCSTATUSLINE_WIDTH' => '0' }, { 'COLUMNS' => '80', 'CCSTATUSLINE_WIDTH' => 'x' }, { 'COLUMNS' => '90.5 x' }].each { |env| add "terminal-width with #{env.inspect}", widths, env: }

# What the user wrote into the settings
def text(value = 'txt', **options) = { type: 'custom-text', customText: value, **options }
def symbol(value = '★', **options) = { type: 'custom-symbol', customSymbol: value, **options }
def link(url = nil, label = nil, **options) = { type: 'link', metadata: { url:, text: label }.compact, **options }
custom_styles = [{}, { color: 'red', bold: true }, { backgroundColor: 'bgBlue', dim: true }, { color: 'gradient:ff0000,0000ff' }, { rawValue: true, metadata: { label: 'L ' } }, { maxWidth: 2 }, { dim: 'parens' }]
['txt', '', ' ', '  a  ', "a\tb\nc", "\e[31mr\e[0m b", "\e]8;;https://a.b\e\\l\e]8;;\e\\", "\e[2Jx\u009b1mq", '日本語 🎉 (x)', "\ue0a0 main", '|', '{home'].each do |value|
  add "custom-text of #{value.inspect}", [*custom_styles.map { |style| [text(value, **style), sep, version] }, [version, sep, symbol(value)]]
  add_power.call "custom-text of #{value.inspect}", [[text(value, backgroundColor: 'bgRed'), symbol(value, backgroundColor: 'bgBlue'), version]], columns: 80
end
add 'custom items without a value', [[{ type: 'custom-text' }, version], [{ type: 'custom-symbol' }, version], [{ type: 'link' }]]
hides = { metadata: { hide: 'merge-target-hidden' } }
chains = [true, 'no-padding'].flat_map do |merge|
  [[symbol(merge:, **hides), empty, version], [symbol(merge:, **hides), model], [symbol(merge:), empty, version], [empty.merge(merge:), text(**hides), version], [model(merge:), text(**hides)],
   [symbol(merge:, **hides), text(merge:, **hides), empty.merge(merge:), text(**hides), version], [symbol(merge:, **hides), text(merge:, **hides), model(merge:), symbol('☆', **hides)],
   [empty.merge(merge:), symbol(merge:, **hides), model], [model(merge:), symbol(merge:, **hides), empty], [symbol(merge:, **hides), text(**hides)], [symbol(merge:, **hides), sep, empty, version],
   [symbol(merge:, **hides), { type: 'flex-separator' }, empty, version], [symbol(**hides), empty, version], [version, sep, symbol(merge:, **hides), empty], [symbol(merge:, metadata: { hide: 'zero, merge-target-hidden' }), empty, sep, version],
   [link('https://a.b', merge:, **{}), empty], [version, sep, symbol(merge:, **hides), empty, sep, model], [empty.merge(merge:), sep, symbol(**hides), model]]
end
chains.each_slice(6).with_index do |lines, i|
  add "merged decorations #{i}", lines
  add "merged decorations #{i} with padding", lines, defaultPadding: ' ', defaultSeparator: '|', env: { 'COLUMNS' => '60' }
  add_power.call "merged decorations #{i}", lines, columns: 60
  add_power.call "merged decorations #{i} aligned", lines, columns: 60, autoAlign: true
end
['https://a.b/c', ' https://a.b/c ', 'http://a.b', 'HTTPS://A.B/C', 'https://a.b/c d', "https://a.b/\e[31mx", "https://a.b/\tx", 'https://a.b/日本', 'https://日本.jp/ x', 'https://', 'https:a.b', 'https:/a.b/x y', 'a.b', 'file:///a', 'javascript:alert(1)', 'ftp://a.b', 'https://a.b:99999', 'https://u:p@a.b/', 'http://[::1]/ q', 'https://a b/', '', ' '].each do |url|
  add "link to #{url.inspect}", [[link(url)], [link(url, ' Docs ')], [link(url, ' ')], [link(url, 'Docs', rawValue: true)], [link(url, 'a (b)', dim: 'parens', color: 'red')]]
end
add 'link to a URL with parentheses', [[link('https://a.b/(x)')]]
add 'link without a URL', [[link], [link(nil, 'x')], [link(nil, 'x', rawValue: true)]]
add 'link cut', [[link('https://a.b/c', 'a long label for a page')]], env: { 'COLUMNS' => '20' }

# Commands of the user's. The time limit leaves room for a busy machine
def command(path, **options) = { type: 'custom-command', commandPath: path, timeout: 20_000, **options }
kept = { preserveColors: true }
{
  'the input' => ['cat', { model: { id: 'x', display_name: 'O"\\/' }, version: '1', cost: { total_cost_usd: 1.5 }, extra: [1, nil, true, {}, []], "é\u007f\u0001\n" => '日本 🎉' }],
  'input with whitespace and numbers' => ['cat', %({ "version" : "1",\n "a": [1.0, -0.0, -2.50, 1e3, 1e21, 1.5e-7, 12345678901234567890, 0.1], "b":"\\u0041\\/\\u00e9", "c":{ } })],
  'a terminal width in the input' => ['cat', '{"terminal_width":{"a":[1]},"version":"1"}'],
  'an empty input' => ['cat', '{}']
}.each { |name, (path, input)| add "custom-command with #{name}", [[command(path)]], input:, env: { 'COLUMNS' => '900' } }
endings = ['echo ok', "printf '  a b \\n\\n'", 'true', 'echo out; echo err >&2; exit 3', '/nonexistent/x', 'kill -9 $$', 'kill -TERM $$', 'kill -HUP $$', 'exit 256', 'echo "$COLUMNS"', 'echo "unclosed', "printf 'a\\nb'", "printf '\\377x\\357\\273\\277'", "printf 'a\\tb'"]
add 'custom-command endings', endings.map { [command(_1), sep, version] }
add 'custom-command endings with colors kept', endings.map { [command(_1, **kept, color: 'red'), sep, version] }
add 'custom-command without a command', [[{ type: 'custom-command' }, sep, version], [command('')], [version]]
add 'custom-command over its time', [[command('echo a; sleep 9', timeout: 300)], [command('echo a; sleep 9 & exit 0', timeout: 300)], [command('sleep 9 & exit 3', timeout: 300)]]
add 'custom-command without a time limit', [[command('echo a', timeout: 0)], [command('echo a', timeout: -1)]]
add 'custom-command with much output', [[command("head -c 1048576 /dev/zero | tr '\\0' x", maxWidth: 20)], [command("head -c 1048577 /dev/zero | tr '\\0' x")]]
counter = 'echo >> "$HOME/runs"; wc -l < "$HOME/runs" | tr -d " "'
[nil, 0, 5, 60].each do |ttl|
  add "custom-command reused for #{ttl.inspect}", [[command(counter), sep, command(counter), sep, command(counter, timeout: 19_000)]], **{ customCommandCacheTtlSeconds: ttl }.compact
  add "custom-command of a session reused for #{ttl.inspect}", [[command(counter), sep, command(counter), sep, command(counter, timeout: 19_000)]], input: { version: '1', session_id: 's' }, **{ customCommandCacheTtlSeconds: ttl }.compact
end
colored = {
  'a color' => '\033[31mred\033[0m rest', 'an open color' => '\033[32;1mopen', 'its default color' => '\033[31mred\033[39m rest', 'a background' => '\033[41mred\033[49m rest\033[m end',
  'many codes' => '\033[1;31mA\033[22mB\033[0;1mC\033[2mD\033[0;44mE\033[38;5;0mF\033[48;5;49mG\033[38;2;0;0;22mH\033[38:5:0mI\033[48:2::0:0:0mJ\033[4:3mK\033[58;5;0mL\033[;mM\033[1;0mN\033[49;42mO\033[0 qP',
  'an 8-bit color' => '\302\23331mred\302\2330m rest', 'tput' => '\033[32mOK\033(B\033[m done', 'a link' => '\033]8;;https://a.b/c\033\\\\link (x)\033]8;;\033\\\\ rest', 'an 8-bit link' => '\302\2358;;https://a.b\302\234link text\302\2358;;\302\234 rest',
  'a BEL link' => '\033]8;;https://a.b\007a long link text\033]8;;\007 rest', 'no text' => '\033[32m\033[0m', 'only a link' => '\033]8;;https://a.b\033\\\\\033]8;;\033\\\\', 'other controls' => '\033[2Ja\033]0;title\007b\033Pq#0\033\\\\c\033=d\033#8e\302\220x\302\234f\bg\rh',
  'an unclosed sequence' => 'ab\033]0;title', 'an unclosed code' => 'ab\033[31', 'an ESC at the end' => 'ab\033', 'a code across text' => 'a\033[日本語m b', 'wide text' => '\033[33m日本語の長い文字列\033[0m', 'emoji' => '\033[33m🎉👩‍💻❤\033[31m️ x\033[0m', 'lines' => 'a\033[31m\nb\033[0m c'
}
item_styles = [{}, { color: 'blue', backgroundColor: 'bgYellow' }, { bold: true, dim: true, backgroundColor: 'ansi256:20' }, { dim: 'parens', bold: true }, { color: 'gradient:ff0000,0000ff' }]
colored.each do |name, text|
  path = "printf '#{text.gsub(/[\u0080-\u{10ffff}]/) { |c| c.bytes.map { format('\\%03o', _1) }.join }}'"
  lines = item_styles.map { |style| [command(path, **kept, **style), sep, version] } + [[command(path), sep, version], *[1, 3, 4, 7, 12].flat_map { |maxWidth| [[command(path, **kept, maxWidth:, color: 'red'), version], [command(path, maxWidth:), version]] }]
  add "custom-command printing #{name}", lines
  add "custom-command printing #{name}, styled", lines, overrideForegroundColor: 'green', overrideBackgroundColor: 'bgBlue', globalBold: true, defaultPadding: ' '
  add "custom-command printing #{name}, in basic colors", lines.first(5), colorLevel: 1, inheritSeparatorColors: true, globalBold: true
  add "custom-command printing #{name}, in a gradient", lines.first(5), overrideForegroundColor: 'gradient:ff0000,0000ff'
  add "custom-command printing #{name}, cut", lines.first(5), env: { 'COLUMNS' => '13' }
  add_power.call "custom-command printing #{name}", lines.first(7), columns: 60
  add_power.call "custom-command printing #{name}, in a theme", lines.first(5) + [[version, command(path, **kept, bold: true)]], columns: 60, theme: 'nord', autoAlign: true, endCaps: ["\ue0b4"]
  add_power.call "custom-command printing #{name}, overridden", lines.first(5), columns: 60, settings: { overrideForegroundColor: 'gradient:ff0000,0000ff', globalBold: true }
end
["\e[31m:\e[0m", "\e]0;t\a|", "a\eb", "\e(B:"].each { |c| add "control sequences in the separator #{c.inspect} of a cut line", [[model, sep(c), version, sep(c), model]], env: { 'COLUMNS' => '30' } }

# How long the cache lasts, and what an expired one costs
timer_kinds = [{}, { compact: 'true' }, { hide: 'empty' }, { ttlSeconds: '3600' }]
timer_lines = timer_kinds.map { |metadata| [{ type: 'cache-timer', metadata: }] }
add_timer = ->(name, cache, lines = timer_lines, **options) { add "cache timer #{name}", [*lines, [version]], input: { prompt_cache: cache, transcript_path: '{home}/transcript.jsonl', version: '1' }, **options }
answered = ->(age, **fields) { JSON.generate(type: 'assistant', timestamp: "{utc#{format('%+d', -age)}}", **fields) }
asked = ->(content = 'x', **fields) { JSON.generate(type: 'user', message: { role: 'user', content: }, **fields) }
used_cache = ->(read, creation) { { message: { usage: { cache_read_input_tokens: read, cache_creation_input_tokens: creation } } } }
[-60, 0, 30, 58, 61, 146, 149, 299, 700, 720, 1790, 1800, 3599, 3600, 90_061].each do |left|
  add_timer.("with #{left} seconds left", { expires_at: "{until#{format('%+d', left)}}" })
  next unless [30, 146, 1790].include?(left)

  %w[5m 1h 2h].each { |ttl| add_timer.("with #{left} seconds left of #{ttl}", { warm: true, caching_observed: true, ttl:, expires_at: "{until#{format('%+d', left)}}" }) }
end
soon = '{until+240}'
[nil, {}, [], { warm: false }, { warm: false, expires_at: soon }, { warm: 'false', expires_at: soon }, { caching_observed: false, warm: false, expires_at: soon }, { caching_observed: 0, expires_at: soon }, { expires_at: nil }, { expires_at: 'x' }, { expires_at: 0 }, { ttl: 5, expires_at: soon }].each do |cache|
  add_timer.("of #{JSON.generate(cache)}", cache, transcript: asked.())
  add_timer.("of #{JSON.generate(cache)} without a transcript", cache)
end
glyphs = { symbolHot: 'H', symbolFresh: 'F', symbolDraining: 'D', symbolUrgent: 'U', symbolCold: 'C' }
styled = [{ metadata: glyphs }, { metadata: glyphs.transform_values { '' } }, { rawValue: true }, { metadata: { label: 'T ' } }].map { |options| [{ type: 'cache-timer', **options }] }
[10, 180, 260, 400].each { |age| add_timer.("styled #{age} seconds after a response", nil, styled, transcript: answered.(age)) }
add_timer.('styled during a request', nil, styled, transcript: asked.())
add_timer.('with other lifetimes', nil, ['7200', '6', '5', '0', '-9', 'abc', '', ' 600x', '1e3', '900.7'].map { |ttl| [{ type: 'cache-timer', metadata: { ttlSeconds: ttl } }] }, transcript: answered.(3))
{
  'an empty transcript' => [''],
  'no records' => ['x', '5', 'null', '[]', '"user"', '{"type":"user"'],
  'a response' => [asked.(), answered.(100)],
  'a request' => [answered.(100), asked.()],
  'a request without a message' => [answered.(100), '{"type":"user"}'],
  'a tool result' => [answered.(100), asked.([{ type: 'tool_result', content: 'x' }])],
  'a subagent' => [answered.(100), asked.(isSidechain: true), answered.(5, isSidechain: true)],
  'an API error' => [answered.(100), asked.(), answered.(5, isApiErrorMessage: true)],
  'only an API error' => [asked.(), answered.(5, isApiErrorMessage: true)],
  'a truthy error mark' => [answered.(100), answered.(5, isApiErrorMessage: 1)],
  'an uncached response' => [answered.(100, **used_cache.(9, 0)), asked.(), answered.(5, **used_cache.(0, 0))],
  'only an uncached response' => [asked.(), answered.(5, **used_cache.(nil, nil))],
  'cache reads' => [answered.(100), answered.(5, **used_cache.(9, 0))],
  'cache writes' => [answered.(100), answered.(5, **used_cache.(0, 9))],
  'counts that cancel out' => [answered.(100), answered.(5, **used_cache.(9, -9))],
  'odd messages' => [answered.(100), answered.(50, message: 'x'), answered.(20, message: { usage: 5 })],
  'an empty usage' => [answered.(100), answered.(20, message: { usage: {} }), answered.(10, message: { usage: [] })],
  'no usage' => [answered.(100), answered.(20, message: { usage: nil })],
  'malformed times' => [answered.(100), '{"type":"assistant","timestamp":"x"}', '{"type":"assistant","timestamp":""}', '{"type":"assistant"}'],
  'an interruption' => [answered.(100), asked.(), asked.([{ type: 'text', text: '[Request interrupted by user]' }])],
  'only an interruption' => [asked.(), asked.('[Request interrupted by user for tool use]')],
  'a request after an interruption' => [answered.(100), asked.('[Request interrupted by user]'), asked.()],
  'a local command' => [answered.(100), asked.('<local-command-caveat>x', isMeta: true), asked.(" \n<command-name>/cost"), asked.('<local-command-stdout>x'), asked.('<local-command-stderr>x')],
  'a prompt command' => [answered.(100), asked.("<command-message>review</command-message>\n<command-name>/review"), asked.('x', isMeta: true)],
  'a marker among other blocks' => [answered.(100), asked.([{ type: 'text', text: '[Request interrupted by user]' }, { type: 'text', text: 'x' }])],
  'a marker in another block' => [answered.(100), asked.([{ type: 'x', text: '[Request interrupted by user]' }])],
  'odd contents' => [answered.(100), asked.([nil])],
  'other records' => [answered.(100), '{"type":"system","x":"user"}', '', ' ', "\u{feff}{\"type\":\"summary\",\"x\":\"assistant\"}"],
  'byte order marks and spaces' => [answered.(100), "\u{feff} #{answered.(20)}\u00a0\r"],
  'escapes' => [answered.(100), '{"type":"\u0075ser"}'],
  'long records' => [answered.(100, content: 'x' * 40_000), asked.(isSidechain: true, content: 'y' * 40_000)],
  'a long request' => [answered.(100), asked.('x' * 40_000)],
  'a response from the future' => [answered.(-500)]
}.each { |name, records| add_timer.("after #{name}", nil, transcript: records.join("\n")) }
[{}, { rawValue: true }, { metadata: { label: 'I ' } }, { numberFormat: { style: 'whole' } }].each do |options|
  add "cache if cold with #{JSON.generate(options)}", [[{ type: 'cache-if-cold', **options }]], input: { prompt_cache: { recache_tokens_if_cold: 45_000 } }
end
[0, -1500, '2500', nil, 'x'].each { |tokens| add "cache if cold of #{tokens.inspect}", [[{ type: 'cache-if-cold' }], [version]], input: { prompt_cache: { recache_tokens_if_cold: tokens }, version: '1' } }

# The context
context = %w[bar length percentage].map { |kind| ->(**metadata) { { type: "context-#{kind}", metadata: } } }
plain = context.map { |widget| [widget.()] }
bar_displays = [nil, 'progress', 'progress-short', 'slider', 'slider-only', 'line', 'other']
every_display = context.values_at(0, 2).flat_map { |w| bar_displays.flat_map { |display| [[w.(**{ display: }.compact)], [w.(**{ display:, inverse: 'true' }.compact)]] } }
def window(**window) = { context_window: window, version: '1' }
counts = { input_tokens: 20_000, output_tokens: 10_000, cache_creation_input_tokens: 5000, cache_read_input_tokens: 5000 }.freeze
used = ->(count, size = 200_000) { window(context_window_size: size, current_usage: count) }
[0, 1, 950, 6250, 18_600, 30_000, 93_750, 199_999, 250_000].each { |count| add "context displays of #{count}", every_display + [plain[1]], input: used.(count) }
add 'context counts', every_display + [plain[1]], input: used.(counts)
[{ rawValue: true }, { metadata: { label: 'C ' } }, { numberFormat: { style: 'compact' } }, { numberFormat: { style: 'whole' } }, { numberFormat: { decimals: 2 } }].each do |options|
  add "context with #{JSON.generate(options)}", plain.map { |(item)| [item.merge(options)] }, input: used.(18_640)
end
add 'context global formats', plain, input: used.(18_640), numberFormat: { token: { decimals: 1 }, percent: { style: 'whole' } }
[
  {}, { used_percentage: 9.3 }, { used_percentage: 120 }, { used_percentage: -5 }, { context_window_size: 200_000, used_percentage: 12.5 }, { context_window_size: 0, used_percentage: 5 },
  { context_window_size: 200_000 }, { context_window_size: 200_000, remaining_percentage: 40 }, { current_usage: 5000 }, { current_usage: '5e3', context_window_size: '1000000' }, { current_usage: -5 },
  { current_usage: {} }, { current_usage: { input_tokens: -1, cache_read_input_tokens: '7' } }, { current_usage: nil, context_window_size: nil, used_percentage: nil },
  { current_usage: 1000, used_percentage: 49 }, { current_usage: [] }, { current_usage: 'x' }, { current_usage: true }, { current_usage: { input_tokens: nil } }, { current_usage: { output_tokens: 'x' } },
  { used_percentage: 'x' }, { remaining_percentage: 'x' }, { context_window_size: 'x' }
].each { |w| add "context of #{JSON.generate(w)}", [*plain, [version]], input: window(**w) }

context_of = ->(name, *records, **input) { add "context of a transcript with #{name}", [*plain, [tokens]], input: { transcript_path: '{home}/transcript.jsonl', **input }, transcript: records.join("\n") }
written = ->(second, count, reason: 'end_turn', id: nil, **fields) { JSON.generate(timestamp: format('2026-01-01T10:00:%02d.000Z', second), **fields, message: { id:, stop_reason: reason, usage: { input_tokens: count, output_tokens: 9, cache_read_input_tokens: 2000 } }.compact) }
unfinished = ->(second, count) { written.(second, count).sub('"end_turn"', 'null') }
compacted = ->(metadata = { postTokens: 1800 }, **fields) { JSON.generate(type: 'system', subtype: 'compact_boundary', compactMetadata: metadata, **fields) }
context_of.('nothing')
context_of.('responses', written.(1, 100), written.(2, 40_000))
context_of.('responses out of order', written.(2, 100), written.(1, 40_000))
context_of.('responses at one time', written.(1, 100), written.(1, 40_000))
context_of.('a response without a time', written.(1, 100), record(40_000))
context_of.('a malformed time', written.(1, 100), written.(2, 40_000, timestamp: 'x'))
context_of.('a sidechain', written.(1, 100), written.(2, 40_000, isSidechain: true))
context_of.('an odd sidechain', written.(1, 100), written.(2, 40_000, isSidechain: 1))
[true, 1, '', nil].each { |error| context_of.("API error #{error.inspect}", written.(1, 100), written.(2, 40_000, isApiErrorMessage: error)) }
context_of.('an unfinished response', written.(1, 100), unfinished.(2, 40_000))
context_of.('a finished response after an unfinished one', unfinished.(2, 40_000), written.(1, 100))
context_of.('late stop reasons', record(5, id: 'x'), JSON.generate(timestamp: '2026-01-01T11:00:00Z', message: { usage: { input_tokens: 5 } }), written.(1, 100))
context_of.('a repeated response', written.(1, 100, id: 'a'), written.(2, 40_000, id: 'a'))
context_of.('a repeated message key', %({"timestamp":"2026-01-01T10:00:00Z","message":1,"message":{"usage":{"input_tokens":5}}}))
context_of.('a compaction', written.(1, 100_000), compacted.())
context_of.('a response after a compaction', written.(5, 100_000), compacted.(), written.(3, 100))
context_of.('two compactions', compacted.(), written.(5, 100_000), compacted.({ postTokens: 7 }))
[{}, nil, [], 5, { postTokens: '5' }, { postTokens: -5 }, { postTokens: 1.5 }].each { |m| context_of.("compaction metadata #{m.inspect}", written.(1, 100), compacted.(m)) }
context_of.('a compaction of a sidechain', written.(1, 100), compacted.(isSidechain: true))
context_of.('an escaped compaction', written.(1, 100), compacted.().sub('compact_', '\u0063ompact_'))
context_of.('a repeated response after a compaction', written.(1, 100, id: 'a'), compacted.(), written.(3, 40_000, id: 'a'))
context_of.('an unfinished response before a compaction', unfinished.(1, 100), compacted.())
context_of.('a compaction with usage', written.(1, 100), compacted.(timestamp: '2026-01-01T10:00:09Z', message: { stop_reason: 'end_turn', usage: { input_tokens: 9 } }))
context_of.('an unfinished compaction with usage', written.(1, 100), compacted.(timestamp: '2026-01-01T10:00:09Z', message: { stop_reason: nil, usage: { input_tokens: 9 } }))
context_of.('a size in the status', written.(1, 40_000), context_window: { context_window_size: 1_000_000 })
context_of.('a percentage in the status', written.(1, 40_000), context_window: { used_percentage: 50 })
context_of.('usage in the status', written.(1, 40_000), context_window: { current_usage: 10 })
add 'context of a missing transcript', plain, input: { transcript_path: '/nonexistent' }

[
  'claude[1m]', 'claude[1M]', 'Opus (1M context)', 'Opus - 1M token context', 'Opus [ 1.5 M )', 'a 1m [200k]', 'a [0k] 1m', 'a [0k] [1m]', 'a 1,000kcontext', 'a 1mTokenContext', 'a 1mtoken',
  'a 1mcontexts 2m', 'a 1m contexts', 'a1m', 'a_1m', 'a-1m', '1.2.3k', '1,,2k', '1_2k', '1.k', "\u65e51m", "1m\u65e5", "1\u3000m", '1m_', '500 k', 'claude-sonnet-4-5-20250929', ' ', 'x[1m', "1\u212A",
  { id: 'a', display_name: 'B (1M)' }, { display_name: 'B (1M)' }, { id: ' ', display_name: 'B (1M)' }, { id: 'a [1m]', display_name: 'B (2M)' }, { id: '4', display_name: 'k' }, {}
].each { |name| add "context window of #{JSON.generate(name)}", [plain[0]], input: { model: name, context_window: { current_usage: 50_000 } } }
['1M', '1_000_000', '1,000,000', '1.5M', '  300k  ', '300 K', '1000', '999', '999.5', '0.9996k', '1.5', 'nope', '0', '-1', '', ' ', '1Mx', "1M\n", '1000.'].each do |size|
  { reported: { context_window_size: 200_000, current_usage: 100_000, used_percentage: 49 }, inferred: { context_window_size: 200_000, used_percentage: 50 }, percent: { used_percentage: 50 } }.each do |name, w|
    add "context override #{size.inspect} of #{name}", plain, input: window(**w), env: { 'CCSTATUSLINE_CONTEXT_WINDOW_SIZE' => size, 'CCSTATUSLINE_CONTEXT_SIZE_FALLBACK' => '500000' }
  end
end
['500000', '5000x', ' 5000', '0', '-5', 'x', '', '1e6'].each { |size| add "context fallback #{size.inspect}", [plain[0]], input: window(current_usage: 1000), env: { 'CCSTATUSLINE_CONTEXT_SIZE_FALLBACK' => size } }

# Speeds, over the session and over its last seconds
speed_kinds = %w[input output total]
speeds = ->(**options) { [speed_kinds.map { |kind| { type: "#{kind}-speed", **options } }.flat_map { [_1, sep] }[..-2]] }
seconds = ->(n, **options) { speeds.(**options, metadata: { windowSeconds: n.to_s, **options[:metadata].to_h }) }
every_window = speeds.() + [1, 2, 3, 5, 10, 60, 3600].flat_map(&seconds)
at = ->(second) { format('2026-01-01T10:%02d:%02d.000Z', *second.divmod(60)) }
asked = ->(second, **fields) { JSON.generate(type: 'user', timestamp: second && at.(second), **fields) }
answered = ->(second, input, output, id: nil, **fields) { JSON.generate(type: 'assistant', timestamp: second && at.(second), message: { id:, usage: { input_tokens: input, output_tokens: output } }.compact, **fields) }
agents = ->(*ids) { ids.map { |id| JSON.generate(type: 'progress', data: { agentId: id }) } }
add_speed = lambda do |name, *records, agents: {}, lines: every_window, **options|
  files = agents.to_h { |path, content| [path, { content: Array(content).join("\n"), age: 0 }] }
  add "speeds #{name}", lines, input: { transcript_path: '{home}/transcript.jsonl' }, transcript: records.join("\n"), files:, **options
end
split = [asked.(0), answered.(3, 100, 60, id: 'a'), answered.(4, 100, 60, id: 'a'), asked.(5), answered.(9, 150, 0, id: 'b'), answered.(10, 150, 90, id: 'b'), answered.(11, 151, 80, id: 'b')]
add_speed.('of nothing')
add_speed.('of nothing, hidden', lines: speeds.(metadata: { hide: 'no-data' }) + seconds.(5, metadata: { hide: 'no-data' }))
add_speed.('of split responses', *split)
[{ rawValue: true }, { metadata: { label: 'S ' } }, { numberFormat: { style: 'whole' } }, { numberFormat: { style: 'compact' } }, { numberFormat: { decimals: 3 } }].each do |options|
  add_speed.("with #{JSON.generate(options)}", *split, lines: speeds.(**options) + seconds.(7, **options))
end
add_speed.('with a global format', *split, numberFormat: { speed: { decimals: 2 }, token: { style: 'whole' } })
add_speed.('with odd windows', *split, lines: ['0', '-5', 'x', '', '5.9', '5s', ' 5', '99999'].flat_map(&seconds))
[9994, 9995, 9999, 10_000, 12_500, 9_999_500].each { |output| add_speed.("of #{output} tokens in 10 seconds", asked.(0), answered.(10, 0, output), lines: speeds.() + speeds.(numberFormat: { style: 'whole' })) }
{ b: 20, c: 120, nil => 20 }.each do |middle, output|
  add_speed.("of a response around #{middle.inspect} with #{output}", asked.(0), answered.(2, 100, 50, id: 'a'), answered.(3, 100, 80, id: 'a'), asked.(4), answered.(5, 200, 30, id: middle), answered.(nil, 100, 20, id: 'a'), asked.(6), answered.(7, 100, output, id: 'a'))
end
add_speed.('of a request before the window', asked.(0), answered.(80, 80, 4000), asked.(85))
add_speed.('before a record of another kind', *split, JSON.generate(type: 'system', timestamp: at.(14)))
add_speed.('before a sidechain and an error', *split, asked.(13, isSidechain: true), answered.(14, 1, 1, isApiErrorMessage: true), answered.(15, 1, 1, isSidechain: true))
add_speed.('of overlapping requests', asked.(0), answered.(8, 10, 20), answered.(6, 30, 40), answered.(9, 50, 60))
add_speed.('of a response before its request', asked.(5), answered.(3, 10, 20), answered.(5, 1, 2))
add_speed.('of a response without a request', answered.(5, 10, 20), answered.(9, 10, 20))
add_speed.('of records without times', asked.(nil), answered.(nil, 7, 9), asked.(1), answered.(nil, 7, 9), answered.(4, 1, 1))
add_speed.('of records without a type', asked.(0), use.(1, 2, 3, 4), JSON.generate(timestamp: at.(5), message: { usage: { input_tokens: 5 } }), answered.(6, 1, 1))
add_speed.('of an odd message', asked.(0, message: 'text'), JSON.generate(type: 'assistant', timestamp: at.(5), message: 'text'), JSON.generate(type: 'assistant', timestamp: at.(5), message: { usage: 0 }), answered.(6, -5, '7'))
add 'speeds of a missing transcript', every_window, input: { transcript_path: '/nonexistent' }
add 'speeds without a transcript path', every_window, input: {}
add 'speeds beside tokens', speeds.() + all_tokens.() + plain, input: { transcript_path: '{home}/transcript.jsonl' }, transcript: split.join("\n")

side = { isSidechain: true }
agent_a = [asked.(5, **side), answered.(15, 150, 300, id: 'a', **side)]
agent_b = ['not json', asked.(20, **side), answered.(25, 25, 50, id: 'a', **side)]
places = { 'subagents/agent-a.jsonl' => agent_a, 'transcript/subagents/agent-b.jsonl' => agent_b }
add_speed.('of named subagents', *split, *agents.('a', 'b', 'missing'), agents: places)
add_speed.('of one named subagent', *split, *agents.('b'), agents: places)
add_speed.('of no named subagent', *split, *agents.(' ', 5, nil), agents: places)
add_speed.('of a subagent named in depth', *split, JSON.generate(x: [{ agentId: { agentId: 'a' } }], agentIds: ['b']), agents: places)
add_speed.('of a subagent named on a sidechain', JSON.generate(isSidechain: true, agentId: 'a'), *split, agents: places)
add_speed.('of a subagent in both places', *split, *agents.('a'), agents: { **places, 'transcript/subagents/agent-a.jsonl' => agent_b })
add_speed.('of a subagent that is a directory', *split, *agents.('a'), agents: { 'subagents/agent-a.jsonl/x' => agent_a })
add_speed.('with a file for the subagents', *split, *agents.('a'), agents: { 'subagents' => agent_a })

# Usage limits, as far as the status tells them
DAY = 86_400
def limit(percent, resets_at = '{now+217728}') = { rate_limits: { seven_day: { used_percentage: percent, resets_at: } }, version: '1' }
displays = [nil, 'time', 'progress', 'progress-short', 'slider', 'slider-only', 'line', 'other']
[{}, { invert: 'true' }, { cursor: 'true' }, { cursor: 'true', invert: 'true' }].each do |metadata|
  lines = displays.map { |display| [weekly(metadata: { display:, **metadata }.compact)] }
  [42.06, 0, 100].each { |percent| add "weekly-usage #{percent} #{metadata.keys.join(' ')}", lines, input: limit(percent) }
end
[-5, 120, 3.125, 46.875, 5, 12.25, 99.95, '42', ' 1e1 '].each do |percent|
  add "weekly-usage #{percent.inspect} percent", displays.map { |display| [weekly(display)] }, input: limit(percent)
end
[nil, -DAY, 0, 1, 1.5, '{now-60}', '{now+691200}'].each do |resets_at|
  add "weekly-usage resetting at #{resets_at.inspect}", [[weekly('slider', **(resets_at ? { metadata: { display: 'slider', cursor: 'true' } } : {}))]], input: limit(5, resets_at)
end
[1e20, -1e20, 'x', '', true].each { |resets_at| add "weekly-usage resetting at #{resets_at.inspect}", [[weekly, version]], input: limit(5, resets_at) }
add 'weekly-usage raw', [[weekly(rawValue: true), sep, version]], input: limit(5)
add 'weekly-usage label', [[weekly(metadata: { label: 'W ' })]], input: limit(5)
add 'weekly-usage format', [[weekly(numberFormat: { style: 'compact' }), sep, weekly('slider', numberFormat: { decimals: 0 })]], input: limit(5)
add 'weekly-usage global format', [[weekly(numberFormat: { style: 'compact' })]], input: limit(42.5), numberFormat: { percent: { style: 'whole' }, token: { decimals: 3 } }
[[], 1, { seven_day: nil }, { seven_day: [] }, { seven_day: { used_percentage: 'x' } }, { seven_day: { used_percentage: true } }].each do |limits|
  add "weekly-usage with rate limits #{JSON.generate(limits)}", [[weekly, version]], input: { rate_limits: limits, version: '1' }
end
{
  'a recent response' => '{"type":"assistant","timestamp":"{iso-120}"}',
  'a recent response before other records' => %({"type":"assistant","timestamp":"{iso-120}"}\n{"type":"user","timestamp":"{iso-1}"}\n),
  'no response' => '{"type":"user","timestamp":"{iso-9999}"}',
  'only failed responses' => %({"type":"assistant","isApiErrorMessage":true,"timestamp":"{iso-9999}"}\n{"type":"assistant","message":{"model":"<synthetic>"},"timestamp":"{iso-9999}"}),
  'a response without a time' => '{"type":"assistant"}',
  'a response from the future' => '{"type":"assistant","timestamp":"{iso+9999}"}'
}.each do |name, transcript|
  add "weekly-usage after #{name}", [[weekly]], input: { **limit(5), transcript_path: '{home}/transcript.jsonl' }, transcript:
end

# Usage limits from the usage API's cache. Cases where the original would ask the
# API aren't here.
def login(access = 'access', refresh = 'refresh') = JSON.generate(claudeAiOauth: { accessToken: access, refreshToken: refresh }.compact)
def cached(age = 10, token: 'refresh', directory: '{home}/.claude', **answer)
  { ".cache/ccstatusline/usage-{sha16:#{directory}}.json" => file({ weeklyUsage: 5, **answer, tokenHash: Digest::SHA256.hexdigest(token)[0, 16] }, age) }
end
def locked(content = { blockedUntil: '{now+20}', error: 'rate-limited' }, age = 0) = { '.cache/ccstatusline/usage-{sha16:{home}/.claude}.lock' => file(content, age) }
def without_login(content) = { '.cache/ccstatusline/usage-{sha16:{home}/.claude}.credentials.lock' => file(content) }
LOGIN = { '.claude/.credentials.json' => file(login) }.freeze
SHOWN = [[weekly, sep, version], [weekly('slider', metadata: { display: 'slider', cursor: 'true' })], [weekly(metadata: { hide: 'no-data' })]].freeze
def add_cached(name, lines: SHOWN, input: { version: '1' }, **options) = add("weekly-usage #{name}", lines, input:, **options)

add_cached 'without a login'
add_cached 'without a login, raw', lines: [[weekly(rawValue: true, metadata: { label: 'W ' })]]
add_cached 'without a login, with any cache', files: cached(token: 'other')
add_cached 'without a login, with an old cache', files: cached(9999, token: 'other', weeklyResetAt: '{iso+217728}')
add_cached 'without a login, with an ended window', files: cached(9999, weeklyResetAt: '{iso-60}')
add_cached 'without a login, with only a reset time', files: cached(weeklyUsage: nil, weeklyResetAt: '{iso+217728}')
add_cached 'without a login, with a cached error', files: cached(error: 'timeout')
add_cached 'without a login, with an unknown cached error', files: cached(error: 'other')
add_cached 'without a login, with a malformed cache', files: cached(sessionUsage: '5')
add_cached 'without a login, with a broken cache', files: { '.cache/ccstatusline/usage-{sha16:{home}/.claude}.json' => file('{') }
add_cached 'without a login, after moments', files: { **LOGIN, **without_login({ blockedUntil: '{now+20}', source: '[null,"{home}/.claude"]' }) }
# Nothing listens at the proxy, so asking the API fails
add_cached 'with the API out of reach', files: LOGIN
add_cached 'with the API out of reach and an old cache', files: { **LOGIN, **cached(9999, weeklyResetAt: '{iso+217728}') }
add_cached 'with a malformed proxy', env: { 'HTTPS_PROXY' => '://bad-proxy' }, files: LOGIN
add_cached 'taking the reset time from the API out of reach', input: limit(50, nil), files: LOGIN
add_cached 'from a cache', files: { **LOGIN, **cached(weeklyResetAt: '{iso+217728}') }
add_cached 'from a cache with an offset', files: { **LOGIN, **cached(weeklyResetAt: '2026-01-01T00:00:00.943648+00:00') }
add_cached 'from a cache without a reset time', files: { **LOGIN, **cached }
add_cached 'from a cache with no date', files: { **LOGIN, **cached(weeklyResetAt: 'never') }
add_cached 'from a cache dated ahead', files: { **LOGIN, **cached(-100) }
add_cached "from a cache by the access token", files: { **LOGIN, **cached(token: 'access') }
add_cached 'after a login was seen as missing elsewhere', files: { **LOGIN, **cached, **without_login({ blockedUntil: '{now+20}', source: '[null,"/other"]' }) }
add_cached 'after a login was seen as missing by a wrong clock', files: { **LOGIN, **cached, **without_login({ blockedUntil: '{now+99}', source: '[null,"{home}/.claude"]' }) }
{
  'rate-limited' => { blockedUntil: '{now+3600}', error: 'rate-limited' }, 'timeout' => { blockedUntil: '{now+20}', error: 'timeout' },
  'parse-error' => { blockedUntil: '{now+20}', error: 'parse-error' }, 'no reason' => { blockedUntil: '{now+20}' },
  'an unknown reason' => { blockedUntil: '{now+20}', error: 'x' }, 'an empty file' => ''
}.each do |name, lock|
  add_cached "locked for #{name}", files: { **LOGIN, **locked(lock) }
  add_cached "locked for #{name}, with an old cache", files: { **LOGIN, **locked(lock), **cached(9999, weeklyResetAt: '{iso+217728}') }
end
add_cached "locked, with another login's cache", files: { **LOGIN, **locked, **cached(token: 'other') }
add_cached 'locked, with an ended window', files: { **LOGIN, **locked, **cached(9999, weeklyResetAt: '{iso-60}') }
add_cached 'locked, with only a reset time', files: { **LOGIN, **locked, **cached(9999, weeklyUsage: nil, weeklyResetAt: '{iso+217728}') }

# The Fable limit, which only the API knows, and the time until the reset
fable = ->(display = nil, **metadata) { { type: 'fable-weekly-usage', metadata: { display:, **metadata }.compact } }
timer = ->(display = nil, **metadata) { { type: 'weekly-reset-timer', metadata: { display:, **metadata }.compact } }
def add_usage(name, lines, input: { version: '1' }, **options) = add(name, lines, input:, **options)
on = 'true'
both = [[fable.(), sep, timer.()], [fable.('slider', cursor: on)], [timer.('line')], [fable.(hide: 'no-data'), sep, timer.(hide: 'no-data')]]
reset = { weeklyResetAt: '{iso+217728}' }
add_usage 'fable and timer from a cache', both, files: { **LOGIN, **cached(**reset, fableUsage: 7, fableResetAt: '{iso+302448}') }
add_usage 'fable and timer from a cache without its reset', both, files: { **LOGIN, **cached(**reset, fableUsage: 0) }
add_usage 'fable and timer from a cache without Fable', both, files: { **LOGIN, **cached(**reset) }
add_usage 'fable and timer from a cache of the session', both, files: { **LOGIN, **cached(weeklyUsage: nil, sessionUsage: 1) }
add_usage 'fable and timer with a status', both, input: limit(5), files: { **LOGIN, **cached(fableUsage: 7) }
add_usage 'fable and timer without a login', both
add_usage 'fable and timer with a status and no login', both, input: limit(5)
add_usage 'fable and timer with the API out of reach', both, files: LOGIN
add_usage 'fable and timer locked, with an ended Fable window', both, files: { **LOGIN, **locked, **cached(9999, **reset, fableUsage: 7, fableResetAt: '{iso-60}') }
add_usage 'fable and timer locked, with an ended week', both, files: { **LOGIN, **locked, **cached(9999, weeklyResetAt: '{iso-60}', fableUsage: 7, fableResetAt: '{iso+302448}') }
add_usage 'fable displays', displays.flat_map { |d| [[fable.(d)], [fable.(d, invert: on, cursor: on)]] }, files: { **LOGIN, **cached(**reset, fableUsage: 42.06) }
add_usage 'timer displays', displays.flat_map { |d| [[timer.(d)], [timer.(d, invert: on, cursor: on)]] }, input: limit(5)
add_usage 'timer alone without a login', [[timer.()], [timer.('slider')], [timer.(hide: 'no-data')]]
add_usage 'timer alone with the API out of reach', [[timer.(), sep, version]], files: LOGIN
add_usage 'timer beside weekly without a login', [[timer.(), sep, weekly]]
texts = [{}, { compact: on }, { hours: on }, { compact: on, hours: on }, { label: 'R ' }].map { |m| [timer.(**m)] } + [[timer.().merge(rawValue: true)]]
['{now+217728}', '{now+90}', '{now+3630}', '{now-60}', '{now+9999999}', 0].each { |at| add_usage "timer text at #{at}", texts, input: limit(5, at) }
flags = [{}, { compact: on }, { hour12: on }, { weekday: on }, { compact: on, hour12: on }, { compact: on, weekday: on }, { hour12: on, weekday: on }, { compact: on, hour12: on, weekday: on }, { timezone: 'UTC' }]
dates = flags.map { |m| [timer.(absolute: on, **m)] }
[1_709_251_140, 1_793_455_200, 1_793_448_300, 1_893_456_000, 951_868_800, -3600, -62_198_755_200].each { |at| add_usage "timer date at #{at}", dates, input: limit(5, at) }

# In December and July. The clocks of some zones changed in 2026, so that their time
# in December differs with the age of the system's data
changed_zones = %w[Africa/Casablanca Africa/El_Aaiun America/Edmonton America/Havana America/Inuvik America/Rainy_River America/Vancouver America/Winnipeg America/Yellowknife Canada/Central Canada/Mountain Canada/Pacific Cuba]
in_zone = ->(zone, **options) { [timer.(absolute: on, timezone: zone, **options)] }
summer = 1_783_123_500
all_zones = File.read(File.join(__dir__, '../src/time-zones.txt')).split("\n\n").last.lines.map { _1[/[^ =\n]+/] } - changed_zones
[1_798_000_500, summer].each do |at|
  add_usage "timer date in all zones at #{at}", all_zones.map { in_zone.(_1) }, input: limit(5, at)
  add_usage "timer date in some zones at #{at}", %w[Asia/Tokyo America/New_York Asia/Kolkata Pacific/Kiritimati UTC utc +09:00 +0930 -03 -00:00 local].flat_map { |zone| flags.take(8).map { in_zone.(zone, **_1) } }, input: limit(5, at), env: { 'TZ' => 'Europe/Berlin' }
end
add_usage 'timer date in unknown zones', ['Not/A_Real_Zone', '', ' UTC', '+9:00', '+24:00', '+09:60', 'Factory', 'asia/tokyo', 'LOCAL'].flat_map { |zone| flags.take(4).map { in_zone.(zone, **_1) } }, input: limit(5, summer)
['Asia/Tokyo', ':Asia/Tokyo', 'UTC', 'US/Eastern', 'Etc/GMT+5', 'GMT', 'Etc/GMT0'].each { |zone| add_usage "timer date in the system's zone #{zone}", flags.take(4).map { in_zone.('local', **_1) }, input: limit(5, summer), env: { 'TZ' => zone } }
offered, _, zone_lines = File.read(File.join(__dir__, '../src/time-zones.txt')).split("\n\n")
# One zone of those with the same abbreviations
kinds = zone_lines.lines(chomp: true).uniq { _1.split(' ', 2)[1] }.map { _1[/[^ =]+/] } - changed_zones
offered.lines.map { _1[/\S+/] }.each do |locale|
  # At midnight and noon
  [summer, summer + 43_200].each do |at|
    add_usage "timer date in #{locale} at #{at}", %w[UTC Asia/Tokyo America/St_Johns +00:00].flat_map { |zone| flags.take(8).map { in_zone.(zone, locale:, **_1) } }, input: limit(5, at)
  end
  [1_798_000_500, summer].each { |at| add_usage "timer date in #{locale} in kinds of zones at #{at}", kinds.map { in_zone.(_1, locale:) }, input: limit(5, at) }
end
# On every weekday
(0..6).each { |day| add_usage "timer weekday #{day}", offered.lines.map { in_zone.('UTC', locale: _1[/\S+/], weekday: on) }, input: limit(5, summer + (day * 86_400)) }
add_usage 'timer date in odd locales', ['de_DE', 'JA-jp', '', ' ', 'e', 'engl', 'en-'].flat_map { |locale| ['Asia/Tokyo', 'UTC', 'Not/Real'].flat_map { |zone| flags.take(4).map { in_zone.(zone, locale:, **_1) } } }, input: limit(5, summer)
add_usage 'timer date in unknown zones and a locale', ['Not/Real', '+9:00', ''].flat_map { |zone| flags.take(8).flat_map { |m| %w[ja-JP ar-SA].map { |locale| in_zone.(zone, locale:, **m) } } }, input: limit(5, summer)
add_usage 'timer date without a zone in a locale', %w[ja-JP ar-SA sv-SE].flat_map { |locale| flags.take(8).map { [timer.(absolute: on, locale:, **_1)] } }, input: limit(5, summer)
add_usage 'reset date in zones', ['Asia/Tokyo', 'America/New_York', 'x'].flat_map { |zone| flags.take(4).map { [{ type: 'reset-timer', metadata: { absolute: on, timezone: zone, **_1 } }] } }, input: { rate_limits: { five_hour: { used_percentage: 5, resets_at: summer } }, version: '1' }

# The week's usage of one model
one = ->(model, display = nil, **metadata) { { type: "weekly-#{model}-usage", metadata: { display:, **metadata }.compact } }
models = %w[sonnet opus]
model_lines = [[one.('sonnet'), sep, one.('opus')], *models.map { |m| [one.(m, 'slider', cursor: on)] }, [one.('sonnet', hide: 'no-data'), sep, version]]
model_limits = ->(**limits) { { rate_limits: limits, version: '1' } }
sonnet = { used_percentage: 8, resets_at: '{now+302448}' }
opus = { used_percentage: 42.06, resets_at: '{now+90000}' }
week = { used_percentage: 5, resets_at: '{now+217728}' }
add_usage 'model displays', models.flat_map { |m| displays.flat_map { |d| [[one.(m, d)], [one.(m, d, invert: on, cursor: on)]] } }, input: model_limits.(seven_day_sonnet: sonnet, seven_day_opus: opus)
add_usage 'model labels', models.flat_map { |m| [[one.(m, label: 'M ')], [one.(m).merge(rawValue: true)], [one.(m).merge(numberFormat: { style: 'whole' })]] }, input: model_limits.(seven_day_sonnet: sonnet, seven_day_opus: opus)
add_usage 'models with the reset of the week', model_lines, input: model_limits.(seven_day: week, seven_day_sonnet: { used_percentage: 8 }, seven_day_opus: { used_percentage: 0, resets_at: nil })
[nil, {}, [], 1, { used_percentage: 'x' }, { used_percentage: 5, resets_at: 1e20 }].each { |l| add_usage "models with a limit of #{JSON.generate(l)}", model_lines, input: model_limits.(seven_day_sonnet: l, seven_day_opus: opus) }
add_usage 'models from a cache', model_lines, files: { **LOGIN, **cached(**reset, weeklySonnetUsage: 8, weeklySonnetResetAt: '{iso+302448}', weeklyOpusUsage: 0) }
add_usage 'models null in the status, from a cache', model_lines, input: model_limits.(seven_day_sonnet: nil, seven_day_opus: nil), files: { **LOGIN, **cached(weeklySonnetUsage: 8, weeklyOpusUsage: 9) }
add_usage 'models locked, with a cache without them', model_lines, files: { **LOGIN, **locked, **cached }
add_usage 'models locked, with a cache of one', model_lines, files: { **LOGIN, **locked, **cached(weeklySonnetUsage: 8) }
add_usage 'models locked, with an ended window', model_lines, files: { **LOGIN, **locked, **cached(9999, **reset, weeklySonnetUsage: 8, weeklySonnetResetAt: '{iso-60}', weeklyOpusUsage: 9) }
add_usage 'models without a login', model_lines
add_usage 'models with the API out of reach', model_lines, files: LOGIN
[['more', 9, '{iso+302448}'], ['less', 7, '{iso+302448}'], ['another window', 9, '{iso+999}']].each do |name, percent, at|
  input = { rate_limits: { seven_day: week, seven_day_sonnet: sonnet, seven_day_opus: opus }, transcript_path: '{home}/transcript.jsonl' }
  add_usage "models idle, with a cache that has #{name}", [[one.('sonnet'), sep, one.('opus'), sep, weekly]], input:, transcript: '{"type":"assistant","timestamp":"{iso-1200}"}',
                                                      files: { **LOGIN, **cached(60, weeklyUsage: 6, **reset, weeklySonnetUsage: percent, weeklySonnetResetAt: at, weeklyOpusUsage: 99, weeklyOpusResetAt: '{iso+90000}') }
end

# The status's percent, with a reset time only the API knows
add_cached 'taking only the reset time from a cache', input: limit(50, nil), files: { **LOGIN, **cached(weeklyResetAt: '{iso+217728}') }
add_cached 'taking no reset time without a login', input: limit(50, nil)

# A session that was left idle 20 minutes ago
idle = '{"type":"assistant","timestamp":"{iso-1200}"}'
hour = '{now+3600}'
over = '{now-600}'
[
  ['more', hour, 60, { weeklyUsage: 55, weeklyResetAt: '{iso+3600}' }],
  ['as much', hour, 60, { weeklyUsage: 50, weeklyResetAt: '{iso+3630}' }],
  ['less', hour, 60, { weeklyUsage: 10, weeklyResetAt: '{iso+3600}' }],
  ['more before the last response', hour, 1800, { weeklyUsage: 55, weeklyResetAt: '{iso+3600}' }],
  ['another window', hour, 60, { weeklyUsage: 55, weeklyResetAt: '{iso+7200}' }],
  ['no window', hour, 60, { weeklyUsage: 55 }],
  ['the next window', over, 60, { weeklyUsage: 3, weeklyResetAt: '{iso+7200}' }],
  ['no next window yet', over, 60, { weeklyUsage: 0 }],
  ['nothing', over, 60, { weeklyUsage: nil, sessionUsage: 1 }],
  ['an ended window too', '{now-9999}', 60, { weeklyUsage: 55, weeklyResetAt: '{iso-600}' }]
].each do |name, resets_at, age, answer|
  add_cached "idle, with a cache that has #{name}", input: { **limit(50, resets_at), transcript_path: '{home}/transcript.jsonl' }, transcript: idle,
                                                    files: { **LOGIN, **locked, **cached(age, **answer) }
end
add_cached 'idle without a login', lines: [[weekly]], input: { **limit(50), transcript_path: '{home}/transcript.jsonl' }, transcript: idle
add_cached 'idle without a login or a reset time', input: { **limit(50, nil), transcript_path: '{home}/transcript.jsonl' }, transcript: idle

# The session's five-hour block. Searching the transcripts for its start depends
# on the hour of the day, so cases do that only where there is none.
block = ->(display = nil, **metadata) { { type: 'block-timer', metadata: { display:, **metadata }.compact } }
every_block = displays.flat_map { |d| [[block.(d)], [block.(d, invert: on, cursor: on)]] } + [[block.(compact: on)], [block.(hide: 'no-data')], [block.(label: 'B ')], [block.().merge(rawValue: true)]]
five_hours = ->(resets_at, percent = 5) { { rate_limits: { five_hour: { used_percentage: percent, resets_at: } }, version: '1' } }
block_cache = ->(**content) { { '.cache/ccstatusline/block-cache-{sha16:{home}/.claude}.json' => file({ configDir: '{home}/.claude', **content }) } }
served = ->(time, **fields) { JSON.generate(timestamp: time, message: { usage: { input_tokens: 1, output_tokens: 1 } }, **fields) }
['{now+4530}', '{now+17970}', '{now-60}', '{now+99999}', 0].each { |at| add_usage "block displays resetting at #{at}", every_block, input: five_hours.(at) }
[1e20, 'x', true].each { |at| add_usage "block resetting at #{at.inspect}", [[block.(), version]], input: five_hours.(at) }
[nil, [], { used_percentage: 'x' }].each { |l| add_usage "block with a limit of #{l.inspect}", [[block.(), version]], input: { rate_limits: { five_hour: l }, version: '1' } }
add_usage 'weekly-usage with a session reset out of range', [[weekly, version]], input: { rate_limits: { five_hour: { resets_at: 1e20 }, seven_day: { used_percentage: 5 } }, version: '1' }
add_usage 'block displays without a block', every_block
add_usage 'block formats', [[block.('slider').merge(numberFormat: { style: 'whole' })], [block.('line').merge(numberFormat: { decimals: 3 })]], input: five_hours.('{now-60}')
add_usage 'block from the usage cache', [[block.(), sep, timer.()]], files: { **LOGIN, **cached(**reset, sessionUsage: 5, sessionResetAt: '{iso+4530}') }
add_usage 'block from a usage cache with no date', [[block.()]], files: { **LOGIN, **cached(sessionUsage: 5, sessionResetAt: 'never'), **block_cache.(startTime: '{iso-5430}') }
add_usage 'block from a usage cache without its reset', [[block.()]], files: { **LOGIN, **cached(sessionUsage: 0), **block_cache.(startTime: '{iso-5430}') }
add_usage 'block locked, with an ended window', [[block.()]], files: { **LOGIN, **locked, **cached(9999, sessionUsage: 5, sessionResetAt: '{iso-60}') }
add_usage 'block beside weekly with the API out of reach', [[block.(), sep, weekly]], files: LOGIN
{
  'a start' => { startTime: '{iso-5430}' }, 'an ended start' => { startTime: '{iso-18060}' }, 'a start ahead' => { startTime: '{iso+60}' }, 'a malformed start' => { startTime: 5 },
  'a start of another directory' => { startTime: '{iso-5430}', configDir: '/other' }, 'a start of no directory' => { startTime: '{iso-5430}', configDir: nil },
  'no block' => { emptyUntil: '{iso+30}' }
}.each { |name, content| add_usage "block from a cache of #{name}", [[block.(), sep, version]], files: block_cache.(**content) }
add_usage 'block cached as missing despite a transcript', [[block.()]], files: { **block_cache.(emptyUntil: '{iso+30}'), '.claude/projects/a/s.jsonl' => file(served.('{iso-1}')) }
add_usage 'block without a recent request', [[block.()]], files: { '.claude/projects/a/s.jsonl' => file([served.('{iso-18060}'), served.('{iso-1}', isSidechain: true), served.('{iso-1}', isApiErrorMessage: true)].join("\n")) }
[['the same window', '{now+3630}', '{iso+3630}', 9], ['the next window', '{now-60}', '{iso+4530}', 1], ['less', '{now+3630}', '{iso+3600}', 1]].each do |name, resets_at, answered_at, percent|
  input = { rate_limits: { five_hour: { used_percentage: 5, resets_at: }, seven_day: { used_percentage: 5, resets_at: '{now+217728}' } }, transcript_path: '{home}/transcript.jsonl' }
  add_usage "block beside weekly, idle, with #{name}", [[block.(), sep, weekly]], input:, transcript: idle, files: { **LOGIN, **cached(60, **reset, sessionUsage: percent, sessionResetAt: answered_at) }
end

# The time until the week's limits at the current pace
until_limit = ->(**metadata) { { type: 'weekly-limit-timer', metadata: } }
until_fable = ->(**metadata) { { type: 'fable-weekly-limit-timer', metadata: } }
limit_lines = [until_limit, until_fable].flat_map { |w| [[w.(), sep, version], [w.(compact: on)], [w.(label: 'L ')], [w.().merge(rawValue: true)]] }
two_days = '{now+172750}'
[72, 50, 0, -1, 99.99999, 100, 120, '72', nil].each { |percent| add_usage "limit timer at #{percent.inspect}", limit_lines.first(4), input: limit(percent, two_days) }
[nil, 0, '{now-60}', '{now+60}', '{now+518340}', '{now+518500}', '{now+999999}'].each { |at| add_usage "limit timer resetting at #{at.inspect}", limit_lines.first(4), input: limit(95, at) }
two_days = '{iso+172750}'
add_usage 'limit timers from a cache', limit_lines, files: { **LOGIN, **cached(weeklyUsage: 80, weeklyResetAt: two_days, fableUsage: 72, fableResetAt: '{iso+86350}') }
add_usage 'limit timers from a cache without a reset for Fable', limit_lines, files: { **LOGIN, **cached(weeklyUsage: 80, weeklyResetAt: two_days, fableUsage: 72) }
add_usage 'limit timers from a cache with no date', limit_lines, files: { **LOGIN, **cached(weeklyUsage: 80, weeklyResetAt: two_days, fableUsage: 72, fableResetAt: 'never') }
add_usage 'limit timers from a cache without Fable', limit_lines, files: { **LOGIN, **cached(weeklyUsage: 80, weeklyResetAt: two_days) }
add_usage 'limit timer for Fable with a status', limit_lines, input: limit(80, '{now+172750}'), files: { **LOGIN, **cached(fableUsage: 72) }
add_usage 'limit timers without a login', limit_lines
add_usage 'limit timers with the API out of reach', limit_lines, files: LOGIN
add_usage 'limit timer beside weekly without a login', [[until_limit.(), sep, weekly]]
add_usage 'limit timers locked, with an ended window', limit_lines, files: { **LOGIN, **locked, **cached(9999, weeklyUsage: 80, weeklyResetAt: two_days, fableUsage: 72, fableResetAt: '{iso-60}') }
add_usage 'limit timer idle, with a cache that has more', [[until_limit.()]], input: { **limit(72, '{now+172750}'), transcript_path: '{home}/transcript.jsonl' }, transcript: idle, files: { **LOGIN, **cached(60, weeklyUsage: 80, weeklyResetAt: two_days) }

# The spending beyond the plan. What remains for each day depends on the date,
# so cases have that only where nothing remains.
extra = ->(name, display = nil, **metadata) { { type: "extra-usage-#{name}", metadata: { display:, **metadata }.compact } }
amounts = %w[used remaining limit]
extras = [*amounts, 'utilization', 'daily-budget']
extra_cache = ->(age = 10, **values) { { **LOGIN, **cached(age, **values.transform_keys { |key| :"extraUsage#{key}" }) } }
all_extra = extras.map { |name| [extra.(name)] }
costs_of = ->(names) { [{ rawValue: true }, { numberFormat: { style: 'compact' } }, { numberFormat: { style: 'whole' } }, { numberFormat: { decimals: 4 } }].flat_map { |o| names.map { |name| [extra.(name).merge(o)] } } }
on_extra = { Enabled: true, Limit: 400_000, Used: 10_600, Utilization: 2.6, Currency: 'USD' }
add_usage 'extra usage', [*all_extra.first(4), *costs_of.(amounts), *amounts.map { |name| [extra.(name, label: 'E ')] }], files: extra_cache.(**on_extra)
add_usage 'extra usage global format', all_extra.first(4), files: extra_cache.(**on_extra), numberFormat: { cost: { style: 'compact' }, percent: { style: 'whole' } }
add_usage 'extra usage displays', displays.flat_map { |d| [[extra.('utilization', d)], [extra.('utilization', d, invert: on, cursor: on)]] }, files: extra_cache.(**on_extra, Utilization: 42.06)
{ 'off' => { Enabled: false }, 'off with amounts' => { **on_extra, Enabled: false }, 'without details' => { Enabled: true }, 'without a limit' => { Enabled: true, Used: 542 }, 'without an amount' => { Enabled: true, Limit: 400_000 },
  'used up' => { Enabled: true, Limit: 50_000, Used: 52_000 }, 'exactly used up' => { Enabled: true, Limit: 50_000, Used: 50_000 }, 'with no limit left to use' => { Enabled: true, Limit: 0, Used: 0 },
  'with only amounts' => { Limit: 50_000, Used: 52_000 }, 'without anything' => {} }.each do |name, values|
  hidden = extras.map { |extra_name| [extra.(extra_name, hide: 'disabled,no-data'), sep, version] }
  add_usage "extra usage #{name}", [*all_extra, *hidden], files: { **extra_cache.(**values), **locked }
end
[-250, 2.6, 0].each { |utilization| add_usage "extra usage of #{utilization}%", [[extra.('utilization')]], files: extra_cache.(**on_extra, Utilization: utilization) }
[0, 0.4, 12.5, 100.5, 99_999.5, -0.1, -123_456, 123_456_789_012, 1e23, 1e-9].each do |cents|
  add_usage "extra usage of #{cents} cents", [[extra.('used')], [extra.('limit')], [extra.('remaining')], *costs_of.(['used'])], files: extra_cache.(Enabled: true, Limit: cents, Used: cents / 3.0)
end
%w[AUD BRL CAD CNY EUR GBP HKD ILS INR JPY KRW MXN NZD PHP TWD VND XAF XCD XCG XOF XPF XXX CHF KWD ZZZ eur US USDT U$D].push('', nil).each do |code|
  add_usage "extra usage in #{code.inspect}", [[extra.('used')], [extra.('used').merge(numberFormat: { style: 'compact' })]], files: extra_cache.(Enabled: true, Limit: 1, Used: -123_450, Currency: code)
end
add_usage 'extra usage locked, with an ended week', all_extra.first(4), files: { **extra_cache.(9999, **on_extra), **locked, **cached(9999, weeklyResetAt: '{iso-60}', **on_extra.transform_keys { |key| :"extraUsage#{key}" }) }
add_usage 'extra usage with a status', [*all_extra.first(4), [weekly]], input: limit(9), files: extra_cache.(**on_extra)
add_usage 'extra usage without a login', all_extra
add_usage 'extra usage with the API out of reach', all_extra, files: LOGIN

# What was spent today. What earlier renders saw is dated today, as the first of
# a month doesn't go by the day before.
# Times in these files are in milliseconds.
ms = ->(offset) { %("{now#{format('%+d', offset)}}"000) }
spend_record = lambda do |baseline, used, seen_at = -60, day = '{day+0}'|
  %({"day":"#{day}","baselineUsed":#{baseline},"lastSeenDay":"#{day}","lastSeenUsed":#{used},"lastSeenAt":#{ms.(seen_at)}})
end
daily = ->(version: 1, **records) { { '.cache/ccstatusline/daily.json' => file(%({"version":#{version},"spend":{#{records.map { |key, record| "\"#{key}\":#{record}" }.join(',')}}})) } }
own = :'{sha16:refresh}'
account = { '.cache/ccstatusline/usage-account.json' => file([{ tokenHash: '{sha16:refresh}', accountKey: 'account:a' }, { tokenHash: 'before', accountKey: 'account:a' }, { tokenHash: 'other', accountKey: 'account:b' }]) }
today_lines = [[extra.('today'), sep, extra.('used'), sep, version], [extra.('today', label: 'T ')], *costs_of.(['today']), [extra.('today', hide: 'disabled,no-data')]]
add_usage 'today', today_lines, files: { **extra_cache.(0, **on_extra), **account, **daily.('account:a': spend_record.(5990, 10_000)) }
add_usage 'today by login', today_lines, files: { **extra_cache.(0, **on_extra), **daily.(own => spend_record.(5990, 10_000)) }
add_usage 'today with a refund', today_lines.first(1), files: { **extra_cache.(0, **on_extra), **account, **daily.('account:a': spend_record.(12_000, 13_000)) }
add_usage 'today in yen', today_lines.first(1), files: { **extra_cache.(0, **on_extra, Currency: 'JPY'), **account, **daily.('account:a': spend_record.(5990, 10_000)) }
add_usage 'today with the records of logins', today_lines.first(1), files: { **extra_cache.(0, **on_extra), **account, **daily.('account:a': spend_record.(5000, 6000, -90), before: spend_record.(3000, 4000, -120), own => spend_record.(8000, 9000), other: spend_record.(1, 2)) }
add_usage 'today with a record from a wrong clock', today_lines.first(1), files: { **extra_cache.(0, **on_extra), **account, **daily.('account:a': spend_record.(5000, 6000), before: spend_record.(3000, 4000, 3600)) }
add_usage 'today with a newer record', today_lines.first(1), files: { **extra_cache.(0, **on_extra), **account, **daily.('account:a': spend_record.(5000, 11_000, 30)) }
add_usage 'today said later than now', today_lines, files: { **extra_cache.(-120, **on_extra), **account }
add_usage 'today from an old cache', today_lines, files: { **extra_cache.(200_000, **on_extra), **locked, **account }
[0, 60].each { |age| add_usage "today with a lock of #{age} seconds", today_lines.first(1), files: { **extra_cache.(0, **on_extra), **account, **daily.('account:a': spend_record.(5990, 10_000)), '.cache/ccstatusline/daily.json.lock' => file('', age) } }
add_usage 'today with the account held off', today_lines.first(1), files: { **extra_cache.(0, **on_extra), **daily.(own => spend_record.(5990, 10_000)), '.cache/ccstatusline/account-email-{sha16:refresh}.lock' => file('{"blockedUntil":"{now+20}","tokenHash":"{sha16:refresh}","kept":1}') }
add_usage 'today with the account asked for', today_lines.first(1), files: { **extra_cache.(0, **on_extra), **daily.(own => spend_record.(5990, 10_000)), '.cache/ccstatusline/account-email-{sha16:refresh}.inflight' => file('{"owner":"x","expiresAt":"{now+20}"}') }
{ 'off' => { Enabled: false }, 'without details' => { Enabled: true }, 'with only an amount' => { Used: 5 }, 'without anything' => {} }.each do |name, values|
  add_usage "today #{name}", today_lines, files: { **extra_cache.(0, **values), **locked, **account, **daily.('account:a': spend_record.(1, 2)) }
end
add_usage 'today without a login', today_lines
add_usage 'today with the API out of reach', today_lines, files: LOGIN

# The spend limit, which only the status has
spent = ->(display = nil, **metadata) { { type: 'spend-limit-usage', metadata: { display:, **metadata }.compact } }
spending = ->(**metadata) { { type: 'spend-limit-amount', metadata: } }
spend_status = ->(limit, **others) { { rate_limits: { spend_limit: limit, **others }, version: '1' } }
spend_lines = [[spent.(), sep, spending.(), sep, version], [spent.(hide: 'no-data'), sep, spending.(hide: 'no-data')]]
full_spend = { used_percentage: 62.8, used_usd: 314.12, limit_usd: 5000, period: 'monthly', resets_at: 1 }
add_usage 'spend limit displays', displays.flat_map { |d| [[spent.(d)], [spent.(d, invert: on, cursor: on)]] }, input: spend_status.(full_spend)
add_usage 'spend limit texts', [spent, spending].flat_map { |w| [{ rawValue: true }, { metadata: { label: 'S ' } }, { numberFormat: { style: 'compact' } }, { numberFormat: { style: 'whole' } }, { numberFormat: { decimals: 3 } }].map { |o| [w.().merge(o)] } }, input: spend_status.(full_spend)
[nil, {}, [], 1, { used_percentage: 112.4 }, { used_percentage: -3 }, { used_percentage: '5', used_usd: '1.005', limit_usd: '2' }, { used_percentage: 'x' }, { used_usd: 1 }, { limit_usd: 1 }, { used_usd: nil, limit_usd: 1 },
 { used_usd: true }, { used_usd: -1.5, limit_usd: 0 }, { **full_spend, period: 5 }, { **full_spend, period: nil }, { **full_spend, resets_at: 1e20 }, { **full_spend, resets_at: 'x' }].each do |l|
  add_usage "spend limit of #{JSON.generate(l)}", spend_lines, input: spend_status.(l)
end
add_usage 'spend limit without rate limits', spend_lines
add_usage 'spend limit with a session reset out of range', spend_lines, input: spend_status.(full_spend, five_hour: { resets_at: 1e20 })
add_usage 'spend limit beside extra usage without a login', [[spent.(), sep, spending.(), sep, extra.('used')]], input: spend_status.(full_spend)
add_usage 'no spend limit beside extra usage without a login', [[spent.(), sep, spending.(), sep, extra.('used')]]

# Where the usage of the session's block is heading. Percents are such that a few
# seconds don't change how they are rounded.
heading = ->(**metadata) { { type: 'block-forecast', metadata: } }
until_session = ->(**metadata) { { type: 'block-limit-timer', metadata: } }
forecast_lines = [[heading.(), sep, until_session.(), sep, version], [heading.(invert: on)], [heading.(label: 'H ')], [heading.().merge(rawValue: true)], [heading.().merge(numberFormat: { style: 'whole' })], [until_session.(compact: on)], [until_session.(label: 'L ')], [until_session.().merge(rawValue: true)]]
login_key = '{home}/.claude#{sha16:refresh}'
history = lambda do |readings, reset: 6180, key: login_key, version: 1|
  readings = readings.map { |first, last, percent| "[#{ms.(first)},#{ms.(last)},#{percent}]" }.join(',')
  { '.cache/ccstatusline/session-usage-history.json' => file(%({"version":#{version},"profiles":{"#{key}":[{"resetAt":#{ms.(reset)},"readings":[#{readings}]}]}})) }
end
climb = [[-3420, -1500, 30], [-1440, -60, 42]]
session_at = ->(percent, reset = 6180) { five_hours.("{now#{format('%+d', reset)}}", percent) }
[42, 35, 61, 99, 100, 120, 0, nil, '42'].each { |percent| add_usage "forecast at #{percent.inspect}", forecast_lines, input: session_at.(percent), files: { **LOGIN, **history.(climb) } }
[[-3420, -1500, 45], [-1440, -60, 61]].then { |steep| add_usage 'forecast of reaching the limit', forecast_lines, input: session_at.(61), files: { **LOGIN, **history.(steep) } }
{ 'over a gap' => [[-5820, -4020, 30], [-420, -60, 42]], 'without a rise' => [[-3420, -60, 42]], 'from a wrong clock' => [*climb, [780, 840, 99]], 'without readings' => [] }.each do |name, readings|
  add_usage "forecast #{name}", forecast_lines.first(1), input: session_at.(42), files: { **LOGIN, **history.(readings) }
end
add_usage 'forecast without a history', forecast_lines, input: session_at.(42), files: LOGIN
add_usage 'forecast without a login', forecast_lines, input: session_at.(42), files: history.(climb, key: '{home}/.claude')
add_usage 'forecast with the history of another login', forecast_lines.first(1), input: session_at.(42), files: { **LOGIN, **history.(climb, key: '{home}/.claude#other') }
add_usage 'forecast with the history of another version', forecast_lines.first(1), input: session_at.(42), files: { **LOGIN, **history.(climb, version: 2) }
add_usage 'forecast with the history of another window', forecast_lines.first(1), input: session_at.(42), files: { **LOGIN, **history.(climb, reset: 6780) }
add_usage 'forecast with a broken history', forecast_lines.first(1), input: session_at.(42), files: { **LOGIN, '.cache/ccstatusline/session-usage-history.json' => file('{') }
[17_700, 17_280, 60, 0, -60].each { |reset| add_usage "forecast with #{reset} seconds left", forecast_lines.first(1), input: session_at.(5, reset), files: LOGIN }
[0, 60].each { |age| add_usage "forecast with a lock of #{age} seconds", forecast_lines.first(1), input: session_at.(47), files: { **LOGIN, **history.(climb), '.cache/ccstatusline/session-usage-history.json.lock' => file('', age) } }
add_usage 'forecast from a cache', forecast_lines, files: { **LOGIN, **history.(climb), **cached(120, sessionUsage: 47, sessionResetAt: '{iso+6180}') }
add_usage 'forecast from a cache without a login', forecast_lines, files: { **history.(climb, key: '{home}/.claude'), **cached(120, sessionUsage: 47, sessionResetAt: '{iso+6180}') }
add_usage 'forecast with the API out of reach', forecast_lines, files: LOGIN
add_usage 'forecast with the limit reached by the API', [[*forecast_lines[0], sep, { type: 'session-usage', metadata: { hide: 'at-limit' } }]], input: session_at.(99), files: { **LOGIN, **history.(climb), **cached(60, sessionUsage: 100, sessionResetAt: '{iso+6180}') }
add_usage 'forecast after a response', forecast_lines.first(1), input: { **session_at.(42), transcript_path: '{home}/transcript.jsonl' }, transcript: '{"type":"assistant","timestamp":"{iso-120}"}', files: { **LOGIN, **history.([[-3420, -1500, 30]]) }
[['more', 47], ['less', 20], ['as much', 42]].each do |name, percent|
  add_usage "forecast idle, with a cache that has #{name}", forecast_lines.first(1), input: { **session_at.(42), transcript_path: '{home}/transcript.jsonl' }, transcript: '{"type":"assistant","timestamp":"{iso-1200}"}',
                                                                  files: { **LOGIN, **history.([[-3420, -1500, 30]]), **cached(60, sessionUsage: percent, sessionResetAt: '{iso+6180}') }
end

# The usage of the session's block and the time until its reset
used = ->(display = nil, **metadata) { { type: 'session-usage', metadata: { display:, **metadata }.compact } }
until_reset = ->(display = nil, **metadata) { { type: 'reset-timer', metadata: { display:, **metadata }.compact } }
session_displays = displays.flat_map { |d| [used, until_reset].flat_map { |w| [[w.(d)], [w.(d, invert: on, cursor: on)]] } }
session_texts = [used, until_reset].flat_map { |w| [[w.(label: 'S ')], [w.().merge(rawValue: true)], [w.('slider').merge(numberFormat: { style: 'whole' })], [w.(hide: 'no-data'), sep, version]] } + [[until_reset.(compact: on)], [until_reset.(hours: on)]]
session_dates = flags.map { |m| [until_reset.(absolute: on, **m)] }
both_session = [[used.(), sep, until_reset.()], [used.('slider', cursor: on)], [until_reset.('line')], [until_reset.(absolute: on)]]
swap = [[used.(hide: 'at-limit'), sep, until_reset.(hide: 'under-limit'), sep, version], [until_reset.(hide: 'no-data,under-limit')], [used.(hide: 'no-data,at-limit')], [used.(), sep, until_reset.()]]
['{now+4530}', '{now+17970}', '{now-60}', '{now+99999}', 0].each { |at| add_usage "session displays resetting at #{at}", session_displays + session_texts, input: five_hours.(at, 23.45) }
[1_793_455_200, 1_793_448_300, 951_868_800, -3600].each { |at| add_usage "session dates at #{at}", session_dates, input: five_hours.(at) }
[nil, 1e20, 'x'].each { |at| add_usage "session resetting at #{at.inspect}", [[used.(), sep, version]], input: five_hours.(at) }
[0, -5, 60, 99.7, 100, 100.4, 120, '100', nil].each { |percent| add_usage "session swap at #{percent.inspect}", swap, input: five_hours.('{now+4530}', percent) }
# With a login, whether the limit is reached is up to the API's percent
[['the limit reached', 60, 100, '{iso+4530}'], ['the limit reached earlier', 9999, 100, '{iso+4530}'], ['the limit of a block that ended', 60, 100, '{iso-60}'], ['the limit reached without a reset', 60, 100, nil],
 ['the limit reached and no date', 60, 100, 'never'], ['the limit not reached', 60, 2, '{iso+4530}'], ['no percent of the session', 60, nil, nil]].each do |name, age, percent, at|
  files = { **LOGIN, **locked, **cached(age, sessionUsage: percent, sessionResetAt: at) }
  add_usage("session swap with a cache of #{name}", swap.first(3), input: five_hours.('{now+4530}', 97), files:)
  add_usage("session swap at the limit with a cache of #{name}", swap.first(3), input: five_hours.('{now+4530}', 100), files:)
  add_usage "session with only a cache of #{name}", both_session.first(3) + swap.first(1), files: { **files, **block_cache.(startTime: '{iso-5430}') }
end
add_usage 'session swap beside a model the cache lacks', [[*swap[0], sep, one.('sonnet')]], input: five_hours.('{now+4530}', 97), files: { **LOGIN, **locked, **cached(60, sessionUsage: 100, sessionResetAt: '{iso+4530}') }
add_usage 'session without a login', both_session + swap
add_usage 'session swap with the API out of reach', swap, input: five_hours.('{now+4530}', 100), files: LOGIN
add_usage 'session alone with the API out of reach', both_session, files: LOGIN
add_usage 'timer of the session alone without a login', [[until_reset.()], [until_reset.('slider')], [until_reset.(hide: 'no-data')]]
add_usage 'session from a cache with no date', both_session, files: { **LOGIN, **cached(sessionUsage: 5, sessionResetAt: 'never'), **block_cache.(startTime: '{iso-5430}') }
add_usage 'session in the block of its transcripts', both_session.first(3), files: { **LOGIN, **cached(sessionUsage: 5), **block_cache.(startTime: '{iso-5430}') }
[['the same block', '{now+3630}', '{iso+3630}', 9], ['the next block', '{now-60}', '{iso+4530}', 1], ['less', '{now+3630}', '{iso+3600}', 1]].each do |name, resets_at, answered_at, percent|
  input = { **five_hours.(resets_at), transcript_path: '{home}/transcript.jsonl' }
  add_usage "session idle, with #{name}", both_session.first(3) + swap.first(1), input:, transcript: idle, files: { **LOGIN, **cached(60, sessionUsage: percent, sessionResetAt: answered_at) }
end
# Without a widget that shows the percent
{ 'the timer at the limit' => [[until_reset.(hide: 'under-limit')]], 'the timers' => [[until_reset.(hide: 'under-limit')], [{ type: 'block-timer' }]], 'the timer always shown' => [[until_reset.()]] }.each do |name, lines|
  { 'at the limit' => { **LOGIN, **cached(60, sessionUsage: 100, sessionResetAt: '{iso+10830}') }, 'under the limit' => { **LOGIN, **cached(60, sessionUsage: 9, sessionResetAt: '{iso+10830}') },
    'from before the session' => { **LOGIN, **locked, **cached(7200, sessionUsage: 100, sessionResetAt: '{iso+10830}') }, 'out of reach' => LOGIN }.each do |cache_name, files|
    [97, 100, nil].each do |percent|
      add_usage "session idle, with only #{name}, #{percent.inspect} reported and the API #{cache_name}", lines, input: { **five_hours.('{now-60}', percent), transcript_path: '{home}/transcript.jsonl' }, transcript: idle, files:
    end
  end
end

# The session's cost and duration, and its worktree
clock = ->(**options) { { type: 'session-clock', **options } }
cost = ->(**options) { { type: 'session-cost', **options } }
zero = { metadata: { hide: 'zero' } }
clocks = [[clock.()], [clock.(rawValue: true)], [clock.(metadata: { label: 'S ' })], [clock.(**zero)]]
costs = [{}, { rawValue: true }, { metadata: { label: 'C ' } }, zero, { numberFormat: { style: 'compact' } }, { numberFormat: { style: 'whole' } }, { numberFormat: { decimals: 4 } }, { numberFormat: { style: 'compact' }, **zero }].map { |o| [cost.(**o)] }
[0, 59_999, 60_000, 3_600_000, 8_100_000, 90_000_000, 60_000.5, -1, -0.5, '90000', 'x', nil, true].each { |ms| add "session-clock of #{ms.inspect}", [*clocks, [version]], input: { cost: { total_duration_ms: ms }, version: '1' } }
[0, 0.004, 0.005, 0.125, 1.005, 2.456, 1234.5, -0.001, -1.255, '2.5', 'x', nil, true].each { |usd| add "session-cost of #{usd.inspect}", [*costs, [version]], input: { cost: { total_cost_usd: usd }, version: '1' } }
add 'session-cost global format', costs, input: { cost: { total_cost_usd: 2.456 } }, numberFormat: { cost: { decimals: 1 } }
[nil, {}, [], 1, { total_api_duration_ms: 'x' }, { total_lines_added: nil }, { total_lines_removed: true }].each { |c| add "session with a cost of #{c.inspect}", [[clock.()], [cost.()], [version]], input: { cost: c, version: '1' } }
timed = ->(time, **fields) { JSON.generate(type: 'user', timestamp: time, **fields) }
{
  'two records' => [timed.('2026-01-01T10:00:00Z'), timed.('2026-01-01T13:20:59Z')], 'one record' => [timed.('2026-01-01T10:00:00Z')], 'nothing' => [], 'no times' => [timed.('x'), timed.(nil), '{'],
  'records out of order' => [timed.('2026-01-01T10:00:00Z'), timed.('2026-01-01T15:00:00Z'), timed.('2026-01-01T09:00:00Z')],
  'untimed ends' => ['{', timed.('x'), timed.('2026-01-01T10:00:00Z', isSidechain: true), timed.('2026-01-01T10:07:00Z'), timed.(nil), '[]', '']
}.each { |name, records| add "session-clock of a transcript with #{name}", clocks, input: { transcript_path: '{home}/transcript.jsonl' }, transcript: records.join("\n") }
add 'session-clock of a missing transcript', clocks, input: { transcript_path: '/nonexistent' }
add 'session-clock of a negative duration and a transcript', clocks, input: { transcript_path: '{home}/transcript.jsonl', cost: { total_duration_ms: -1 } }, transcript: [timed.('2026-01-01T10:00:00Z'), timed.('2026-01-01T10:07:00Z')].join("\n")
worktree_name = { type: 'worktree-name' }
['my-feature', '', ' ', "a\e[2Jb", nil, 1].each { |name| add "worktree-name #{name.inspect}", [[worktree_name, sep, version], [worktree_name.merge(rawValue: true, metadata: { label: 'W ' })]], input: { worktree: { name: }, version: '1' } }
[nil, {}, [], 1, { path: 1 }, { branch: nil }, { original_cwd: 1 }, { original_branch: 1 }].each { |w| add "worktree-name with a worktree of #{w.inspect}", [[worktree_name, version]], input: { worktree: w, version: '1' } }

worktree = ->(**options) { { type: 'git-worktree', **options } }
%w[main main/sub worktree unborn detached outside missing main/malformed main/.git planted/repo.git/refs].each do |directory|
  add "git-worktree in #{directory}", [[worktree.()], [worktree.(rawValue: true)], [worktree.(metadata: { hide: 'no-git' })], [worktree.(character: 'W')], [worktree.(character: '')]], input: { cwd: "{root}/#{directory}" }
end
%w[main worktree 👩‍💻worktree outside].each do |directory|
  add "git-worktree shortened in #{directory}", [[worktree.(metadata: { fishStyle: 'true' }), sep, worktree.(rawValue: true, metadata: { fishStyle: 'true' }), sep, worktree.(metadata: { fishStyle: 'false' })]], input: { cwd: "{root}/#{directory}" }
end
add 'git-worktree beside git-branch', [[branch, sep, worktree.()]], input: { cwd: '{root}/worktree' }

# Powerline
flex = { type: 'flex-separator' }.freeze
gap = { type: 'renders-nothing', merge: true }.freeze
colored = [model(backgroundColor: 'bgBlue'), version(color: 'black', backgroundColor: 'bgBrightYellow'), model(rawValue: true, backgroundColor: 'hex:5F87af'), version(rawValue: true, backgroundColor: 'ansi256:88')].freeze
add_power.('defaults', [colored, [], colored])
add_power.('disabled', [colored], enabled: false, theme: 'nord')
add_power.('without backgrounds', [[model, version], [model(backgroundColor: 'bgRed'), version, model(backgroundColor: 'bgRed')], [model(backgroundColor: ''), version(color: '')]], startCaps: ['<'], endCaps: ['>'])
add_power.('of one background', [[model(backgroundColor: 'bgRed'), version(backgroundColor: 'bgRed')]] * 2, separators: %w[1 2], separatorInvertBackground: [false, true])
add_power.('inverted', [colored, [model, *colored, model]], separators: ["\uE0B2"], separatorInvertBackground: [true])
add_power.('without separators', [colored], separators: [], separatorInvertBackground: [])
add_power.('in turn', [colored, [model, flex, version, model], [empty], colored.rotate], separators: ["\uE0B0", "\uE0B1", 'x'], separatorInvertBackground: [false, true], startCaps: ["\uE0B2", '', "\uE0B6"], endCaps: ["\uE0B0", "\uE0B4"])
add_power.('with separators and empty widgets', [[sep, colored[0], sep, sep('-'), empty, colored[1], empty, sep], [empty, sep, empty], [flex], [flex, empty]], theme: 'nord')
add_power.('with an unknown theme', [colored], theme: 'other')
add_power.('with the custom theme', [colored], theme: 'custom')
add_power.('with a theme and unknown colors', [[model(color: 'x', backgroundColor: 'bgx'), version(color: 'bgRed', backgroundColor: 'red'), model(backgroundColor: 'bgBrightRED')]], endCaps: ['>'])
%w[nord nord-aurora monokai solarized minimal dracula catppuccin gruvbox onedark tokyonight].each do |theme|
  (0..3).each { |level| add_power.("theme #{theme} at level #{level}", [colored + colored[0, 2]], settings: { colorLevel: level }, theme:) }
end
(0..3).each { |level| add_power.("at level #{level}", [(COLORS + BACKGROUNDS).map { model(rawValue: true, color: _1, backgroundColor: _1) }, colored], settings: { colorLevel: level }, startCaps: ['<'], endCaps: ['>']) }
add_power.('theme over lines', [colored[0, 3], [empty], [model(merge: true), version, model], [colored[0]]], theme: 'dracula', continueThemeAcrossLines: true)
[true, false].each { |on| add_power.("theme after an invisible line #{on}", [[model(rawValue: true)], [version]], input: { model: ' ', version: '1' }, theme: 'dracula', continueThemeAcrossLines: on, startCaps: %w[1 2]) }
[{ bold: true }, { dim: true }, { bold: true, dim: true }, { dim: 'parens' }, { bold: true, dim: 'parens' }].each do |style|
  lines = [[model(**style, metadata: { label: '(a) (b' }), version, model(**style)], [model(**style), flex, version(**style), flex], [model(**style, merge: true), version(**style)]]
  [[], ['>']].each { |endCaps| add_power.("style #{style} with #{endCaps.size} caps", lines, columns: 80, endCaps:) }
end
add_power.('with global bold', [colored, [colored[0], flex, colored[1]]], columns: 60, settings: { globalBold: true }, startCaps: ['<'])
%w[both left right].each do |side|
  [true, 'no-padding'].each do |merge|
    add_power.("padding #{side} with merge #{merge}", [[model(merge:), version, model], [model(merge:), gap, version(merge:), model(merge:)], [model(merge:), empty, version], [model(merge:), sep, version], [model(merge:), flex, version(merge:), empty]],
               columns: 90, settings: { defaultPadding: ' ', defaultPaddingSide: side }, theme: 'nord', autoAlign: true)
  end
end
add_power.('overrides', [colored], settings: { overrideForegroundColor: 'green', overrideBackgroundColor: 'bgBlack', defaultSeparator: '|', inheritSeparatorColors: true })
add_power.('override over a theme', [colored], settings: { overrideForegroundColor: 'hex:123456' }, theme: 'nord')
add_power.('override none', [colored], settings: { overrideForegroundColor: 'none' })
add_power.('minimalist', [colored], settings: { minimalistMode: true })
[true, false].each { |exclude| add_power.("aligned, exclude #{exclude}", [[model, version(excludeFromAutoAlign: exclude), model], [version(merge: true), model(excludeFromAutoAlign: exclude), version], [version, version, version], [model(merge: true, excludeFromAutoAlign: exclude), version]], autoAlign: true, endCaps: ['>'], settings: { defaultPadding: ' ' }) }
add_power.('aligned beside a flex separator', [[model(merge: true), flex, version], [version, model]], columns: 70, autoAlign: true)
names = ['日本語モデル 🚀', "e\u0301 ⚠ ⚠\uFE0F ❤ ❤\uFE0F", "👩‍💻👍🏽 🇯🇵🇦🇦 1\uFE0F\u20E3", "\uF167 \u{F167A} \uE0B0", "\e[31mred\e[0m \e]8;;https://example.com/\e\\link\e]8;;\e\\ tail", "\u0915\u094D\u0937\u093F \u1000\u102B \uFF76\uFF9E \u304B\u3099", 'plain']
names.each do |name|
  lines = [[model(rawValue: true, backgroundColor: 'bgBlue'), flex, version(backgroundColor: 'bgRed')], [version, model]]
  [1, 5, 6, 8, 9, 12, 14, 17, 22, 40].each { |columns| add_power.("#{name.inspect} in #{columns} columns", lines, columns:, input: { model: name, version: '1.2' }, autoAlign: true, endCaps: ["\uE0B0"]) }
end
add_power.('aligned with wide padding', [[model, version], [version, model]], settings: { defaultPadding: "\u3000" }, autoAlign: true)
{ 'an explicit width' => { 'CCSTATUSLINE_WIDTH' => '40', 'COLUMNS' => '60' }, 'a malformed width' => { 'CCSTATUSLINE_WIDTH' => 'x', 'COLUMNS' => '60x' } }.each do |name, env|
  add "powerline in #{name}", [[model, flex, version]], env:, powerline: { enabled: true }
end

# Merging, flex separators and the width of the terminal, without Powerline
add_wide = ->(name, lines, columns: 60, input: STATUS, **settings) { add name, lines, input:, env: { 'COLUMNS' => columns.to_s }, **settings }
[true, 'no-padding'].each do |merge|
  joined = [[model(merge:), version, model], [model(merge:), empty, version], [model(merge:), gap, sep, version], [model(merge:), empty, sep, version], [model(merge:), sep, version], [model(merge:), flex, version], [model(merge:), empty], [model(merge:), gap]]
  %w[both left right].each { |side| add_wide.("merge #{merge} with padding #{side}", joined, defaultPadding: ' ', defaultPaddingSide: side) }
  add_wide.("merge #{merge} with a default separator", joined, defaultPadding: ' ', defaultSeparator: '|', inheritSeparatorColors: true)
  add_wide.("merge #{merge} with backgrounds", joined.map { |line| line.map { _1.key?(:type) && _1[:type] == 'model' ? _1.merge(backgroundColor: 'bgBlue') : _1 } }, defaultPadding: ' ')
end
flexed = [[model, flex, version], [flex, model], [model, flex], [model, flex, flex, version, flex, model], [model, sep, flex, sep, version], [model, sep(' '), empty, flex, version], [model, flex, empty, sep, version], [flex], [model, version]]
[5, 6, 9, 20, 41, 60].each { |columns| add_wide.("flex separators in #{columns} columns", flexed, columns:) }
add_wide.('flex separators with default separators and padding', flexed, defaultPadding: ' ', defaultSeparator: ',')
add_wide.('flex separators with overrides', flexed, defaultPadding: ' ', defaultSeparator: ',', overrideForegroundColor: 'red', overrideBackgroundColor: 'bgWhite')
names.each { |name| [6, 9, 14, 22].each { |columns| add_wide.("#{name.inspect} cut to #{columns} columns", [[model(rawValue: true, bold: true), flex, version]], columns:, input: { model: name, version: '1.2' }) } }
parens = [[model(dim: 'parens', metadata: { label: '(a) (b' }), sep, version(dim: 'parens'), sep, model(dim: 'parens', bold: true, metadata: { label: '((x)' })]]
add_wide.('dim parentheses', parens, input: { model: 'A (b) c', version: '(1)' }, inheritSeparatorColors: true)
add_wide.('dim parentheses in separators', [[model, sep('(', dim: 'parens'), sep('(-)', dim: 'parens'), version]])

# Gradients
presets = %w[atlas cristal teen mind morning vice passion fruit instagram retro summer rainbow pastel ATLAS]
specs = ['FF0000-0000FF', 'hex:112233,#ABCDEF , 00ff00', 'FF0000', 'x,y', '', '000000-ffffff', '808080-818181', 'hex:FF0000-hex:0000FF', 'zz-FF0000-00FF00'].map { "gradient:#{_1}" }
(0..3).each do |level|
  add_wide.("gradient presets at level #{level}", presets.map { |name| [model(color: "gradient:#{name}")] }, colorLevel: level)
  add_wide.("gradients at level #{level}", specs.map { |spec| [model(color: spec), sep, version(backgroundColor: spec), sep(color: spec), version(color: spec, bold: true, dim: 'parens')] }, columns: 90, colorLevel: level)
  specs.each { |spec| add_wide.("gradient #{spec} over lines at level #{level}", [*flexed, *parens], columns: 40, colorLevel: level, overrideForegroundColor: spec, defaultPadding: ' ', defaultSeparator: '|') }
  [specs[0], specs[2], 'gradient:retro'].each do |spec|
    add_power.("gradient #{spec} at level #{level}", [colored, [model(dim: 'parens'), flex, version(merge: true), model], [model]], columns: 80, settings: { colorLevel: level, overrideForegroundColor: spec }, startCaps: ['<'], endCaps: ['>'], autoAlign: true)
  end
  add_power.("gradient colors at level #{level}", [specs.first(4).flat_map { [model(color: _1), version(backgroundColor: _1)] }], settings: { colorLevel: level }, endCaps: ['>'])
end
add_wide.('gradient background override', [[model, sep, version]], overrideBackgroundColor: specs[0], defaultPadding: ' ')
add_wide.('gradient inherited by separators', [[model(color: specs[0]), sep, version]], inheritSeparatorColors: true)
names.each { |name| add_wide.("gradient over #{name.inspect}", [[model(color: specs[0])], [model, sep, version]], input: { model: name, version: '1.2' }, colorLevel: 3); add_wide.("gradient line over #{name.inspect}", [[model, sep, version]], input: { model: name, version: '1.2' }, overrideForegroundColor: specs[0]) }

# The state of the work tree
add_git = lambda do |name, types, directories, options, **settings|
  directories.each { |directory| add "#{name} in #{directory}", types.map { |type| options.map { |o| { type:, **o } } }, input: { cwd: "{root}/#{directory}" }, **settings }
end
work_trees = %w[changes changes/sub conflict filter-upper filter-a=b main worktree unborn detached outside missing main/malformed main/.git planted/repo.git/refs]
status_widgets = %w[git-status git-staged git-unstaged git-untracked git-clean-status git-staged-files git-unstaged-files git-untracked-files]
# Git isn't run in filter-a=b. The original shows no changes there, and the port an error.
runnable = work_trees - ['filter-a=b']
add_git.('git status', status_widgets, runnable, [{}, { rawValue: true }, { metadata: { hide: 'no-git' } }, { metadata: { hide: 'zero' } }], defaultSeparator: '|')
symbols = { symbolConflicts: 'C', symbolStaged: 'S', symbolUnstaged: '', symbolUntracked: 'T', symbolClean: 'ok', symbolDirty: 'no', label: 'L ' }
add_git.('git status with symbols', status_widgets, %w[changes conflict detached outside], [{ character: '★', metadata: symbols }, { character: '' }, { character: '★', metadata: symbols, rawValue: true }], defaultSeparator: '|')
add_git.('git status without caching', status_widgets, %w[changes], [{}], gitCacheTtlSeconds: 0)

line_widgets = %w[git-changes git-insertions git-deletions]
add_git.('git diff', line_widgets, runnable, [{}, { rawValue: true, character: 'x' }, { metadata: { hide: 'no-git' } }, { metadata: { hide: 'zero' } }, { metadata: { symbolInsertions: '▲', symbolDeletions: '' } }], defaultSeparator: '|')
add_git.('git diff beside git status', [*line_widgets, 'git-status', 'git-branch'], %w[changes conflict], [{}])

clean = { zeroDisplay: 'clean' }
add_git.('git-conflicts', %w[git-conflicts], ['conflict-names', *work_trees], [{}, { rawValue: true }, { metadata: { hide: 'no-git' } }, { metadata: { hide: 'zero' } }, { metadata: clean }, { metadata: clean, rawValue: true }, { character: '', metadata: { **clean, symbolClean: 'ok' } }, { metadata: { **clean, hide: 'zero' } }], defaultSeparator: '|')

tracking = %w[ahead behind diverged even gone].map { "tracking-#{_1}" }
add_git.('git-sha', %w[git-sha], work_trees, [{}, { rawValue: true }, { metadata: { hide: 'no-git' } }], defaultSeparator: '|')
add_git.('git-ahead-behind', %w[git-ahead-behind], [*tracking, *work_trees], [{}, { rawValue: true }, *['', 'zero', 'no-git', 'no-upstream', 'no-git,no-upstream'].flat_map { |hide| [{ metadata: { hide: } }, { rawValue: true, metadata: { hide: } }] }, { metadata: { symbolAhead: 'A', symbolBehind: '', hide: '' } }], defaultSeparator: '|')

root_names = ['root dir #1%', 'root back\\slash', 'root とても長い名前🎉']
links = %w[vscode cursor zed vim].map { |ide| { linkToIDE: ide } } << { linkToCursor: 'true' }
add_git.('git-root-dir', %w[git-root-dir], [*root_names, *work_trees], [{}, { rawValue: true, character: 'x' }, { metadata: { hide: 'no-git' } }, *links.map { { metadata: _1 } }, *[1, 3, 4, 8, 9.5, 0, -1].map { { maxWidth: _1 } }, { maxWidth: 8, metadata: links.first }], defaultSeparator: '|')

remote_urls = File.readlines(File.join(File.dirname(REPOSITORIES), 'remote-urls.txt')).size
remote_widgets = %w[owner repo owner-repo].flat_map { ["git-origin-#{_1}", "git-upstream-#{_1}"] } << 'git-is-fork'
link = { linkToRepo: 'true' }
remotes = %w[both renamed same inverted not-inverted tracked nested unreadable].map { "remotes-#{_1}" }
add_git.('git remotes', remote_widgets, [*remotes, *work_trees], [{}, { rawValue: true, character: 'x' }, { character: '' }, { metadata: link }, { metadata: { ownerOnlyWhenFork: 'true' } }, { metadata: { hide: 'no-remote' } }, { metadata: { hide: 'no-upstream,not-fork' } }], defaultSeparator: '|')
add_git.('git remote', %w[git-origin-owner git-origin-repo], (1..remote_urls).map { "remote-url-#{_1}" }, [{}, { metadata: link }], defaultSeparator: '|')

branch_options = [
  {}, { metadata: link }, { metadata: { linkToGitHub: 'true' } }, { metadata: { linkToRepo: 'false', linkToGitHub: 'true' } },
  { metadata: { fishStyle: 'true' } }, { rawValue: true, character: 'x', metadata: { fishStyle: 'true', **link } },
  *[1, 2, 3, 4, 8, 9.5, 0, -1].map { { maxWidth: _1 } }, { maxWidth: 8, metadata: link }, { maxWidth: 5, metadata: { fishStyle: 'true', hide: 'no-git' } }
]
add_git.('git-branch options', %w[git-branch], %w[branch-slash branch-detached branch-emoji main outside remotes-both], branch_options, defaultSeparator: '|')
add_git.('git-branch link', %w[git-branch], (1..remote_urls).map { "remote-url-#{_1}" }, [{ metadata: link }])

# The settings file: missing, unreadable or with one value that may be wrong
add_file = lambda do |name, content, files: nil|
  CASES << { name: "settings file #{name}", settings: content, input: JSON.generate(STATUS.merge(cwd: '{root}/main')), jj: false, files: }.compact
end
add_file.('missing', nil)
add_file.('that is a directory', nil, files: { 'settings.json/x' => file('') })
['', '{', '[]', '1', 'null', '"x"', "\uFEFF{}", '{"version":"4"}', '{"version":null}', '{"version":4}', '{"version":5}', ' {"version":4.0}'].each { |text| add_file.("of #{text.inspect}", text) }
SOME_VALID = {
  'colorLevel' => [0, 3, 4], 'defaultPaddingSide' => ['left'], 'numberFormat' => [{ token: nil }], 'dim' => ['parens'], 'merge' => ['no-padding'], 'metadata' => [{ a: 'x' }],
  'gitCacheTtlSeconds' => [60, 60.5], 'terminalWidthCacheTtlSeconds' => [300, 301], 'customCommandCacheTtlSeconds' => [60, 61],
  'style' => ['compact'], 'decimals' => [6, 7], 'lines' => [[[]], [[], [1]]], 'separatorInvertBackground' => [[true]], 'updatemessage' => [{ message: ' ', remaining: 1 }]
}.freeze
one_item = { version: 4, lines: [[{ id: '1', type: 'model' }]] }
values = [nil, true, 2.0, 0.5, -1, 'x', '', [], [1], ['x'], {}, { a: 1 }]
add_values = ->(name, &change) { (values + SOME_VALID.fetch(name[/\w+\z/], [])).each { |value| add_file.("with #{name} #{value.inspect}", JSON.generate(change.(value))) } }
%i[lines colorLevel defaultSeparator defaultPaddingSide globalBold numberFormat gitCacheTtlSeconds terminalWidthCacheTtlSeconds customCommandCacheTtlSeconds powerline updatemessage installation].each do |key|
  add_values.(key.to_s) { |value| { **one_item, key => value } }
end
%i[id type color bold dim numberFormat maxWidth timeout merge metadata].each do |key|
  add_values.("a widget's #{key}") { |value| { version: 4, lines: [[{ id: '1', type: 'model', key => value }]] } }
end
%i[style decimals].each { |key| add_values.("numberFormat.token.#{key}") { |value| { **one_item, numberFormat: { token: { key => value } } } } }
%i[enabled separators separatorInvertBackground theme].each { |key| add_values.("powerline.#{key}") { |value| { **one_item, powerline: { key => value } } } }
%i[message remaining].each { |key| add_values.("updatemessage.#{key}") { |value| { **one_item, updatemessage: { key => value } } } }
[{ method: 'pinned' }, { method: 'pinned', installedVersion: '1' }, { method: 'pinned', installedVersion: 1 }, { method: 'x' },
 *%w[auto-update self-managed unknown].flat_map { |method| [{ method: }, *['npm', 'bun', 'unknown', 'x', nil].map { { method:, packageManager: _1 } }] }].each do |installation|
  add_file.("with installation #{installation}", JSON.generate({ **one_item, installation: }))
end

# Older formats, and settings without a version that aren't of the first
hide_flags = %w[hideNoGit hideNoJj hideNoRemote hideZero hideWhenEmpty hideIfDisabled hideStatus hideTitle hideWhenNotFork]
hide_kinds = %w[git-branch git-changes git-insertions git-deletions git-staged-files git-unstaged-files git-untracked-files git-clean-status git-root-dir git-worktree git-status git-staged git-unstaged git-untracked git-conflicts git-sha git-ci-status git-ahead-behind git-review git-pr git-origin-owner git-origin-repo git-origin-owner-repo git-upstream-owner git-upstream-repo git-upstream-owner-repo git-is-fork jj-bookmarks jj-workspace jj-root-dir jj-changes jj-insertions jj-deletions jj-description jj-revision compaction-counter skills cache-read cache-write cache-hit-rate cache-timer extra-usage-utilization extra-usage-remaining extra-usage-used model toString __proto__]
old_metadata = [
  *hide_flags.map { { _1 => 'true' } }, *hide_flags.map { { _1 => 'false', 'z' => 'x' } }, hide_flags.to_h { [_1, 'true'] },
  { hide: '', hideNoGit: 'false' }, { hideTitle: 'x', hide: ' zero,,no-git , other,no-data', a: 'b' }, { hide: 'zero' }, { zeroDisplay: 'hidden' }, { zeroDisplay: 'clean', hideNoGit: 'true' }, { zeroDisplay: 'hidden', hide: 'no-git', a: 'b' }, {}
]
hide_kinds.each do |type|
  # Written but not shown, as the lines go on after what fits
  items = old_metadata.each_with_index.map { |metadata, i| { type:, id: i.to_s, metadata:, color: 'red' } }
  add_file.("of version 3 with #{type}", JSON.generate({ lines: [items], version: 3, unknown: { b: 1, a: 2.0 } }))
end
old_line = [[{ id: '1', type: 'git-branch', metadata: { hideNoGit: 'true' } }, { id: '2', type: 'separator' }, { id: '3', type: 'model' }]]
[3, 3.0, 3.5, 0, -1].each { |version| add_file.("of version #{version}", JSON.generate({ version:, lines: old_line, colorLevel: 3, defaultPadding: ' ' })) }
add_file.('of version 3 that is formatted', JSON.pretty_generate({ version: 3, lines: [[], *old_line], numberFormat: {}, installation: { method: 'pinned' } }))
add_file.('of version 3 without lines', '{"version":3}')
add_file.('of version 3 with an invalid value', JSON.generate({ version: 3, lines: old_line, colorLevel: 9 }))
add_file.('of version 3 with strange widgets', JSON.generate({ version: 3, lines: [[{ id: '1', type: 'git-branch', metadata: { hideNoGit: 'true', hide: 1 } }]] }))
add_file.('of version 3 with metadata that is a list', JSON.generate({ version: 3, lines: [[{ id: '1', type: 'git-branch', metadata: ['hideNoGit'] }]] }))
add_file.('of version 3 without a backup', JSON.generate({ version: 3, lines: old_line }), files: { 'settings.json.v3.bak/x' => file('') })
add_file.('of version 3 with an older backup', JSON.generate({ version: 3, lines: old_line }), files: { 'settings.json.v3.bak' => file('x') })
{ defaultPaddingSide: 'left', numberFormat: {}, gitCacheTtlSeconds: 5, terminalWidthCacheTtlSeconds: 5, customCommandCacheTtlSeconds: 0, minimalistMode: false, powerline: {}, updatemessage: {}, installation: { method: 'pinned' } }.each do |key, value|
  add_file.("without a version but with #{key}", JSON.generate({ lines: old_line, key => value }))
end
add_file.('without a version but with a later setting that is invalid', JSON.generate({ lines: old_line, minimalistMode: 1 }))

# The message about an update, whose count goes down in the file. Saving adds the
# defaults and drops what isn't known
update = { message: 'updated', remaining: 12 }
[12, 2, 1.5, 1, 0.5, 0, -1].each { |remaining| add_file.("with an update shown #{remaining} times", JSON.generate({ **one_item, updatemessage: { x: 1, remaining:, message: 'updated' } })) }
["a\nb", "\ttab  spaces ", "\e[31mred\e[0m \e[2Jgone", '日本🎉', "\u3000"].each { |message| add_file.("with the update #{message.inspect}", JSON.generate({ **one_item, updatemessage: { message:, remaining: 3 } })) }
all_settings = {
  installation: { packageManager: 'npm', method: 'pinned', installedVersion: '1' }, powerline: { continueThemeAcrossLines: true, theme: 'nord', x: 1 }, updatemessage: update, minimalistMode: false, x: { y: 1 },
  numberFormat: { cost: { decimals: 1.0, x: 1 }, x: 1, token: { decimals: 2, style: 'compact' } }, globalBold: true, defaultPaddingSide: 'left', defaultPadding: ' ', defaultSeparator: '|', colorLevel: 3.0,
  lines: [[{ metadata: { z: '1', a: '2' }, numberFormat: { x: 1, style: 'whole' }, merge: 'no-padding', dim: 'parens', bold: true, x: 1, color: 'red', type: 'model', id: '1' }, { type: 'git-pr', id: '2', maxWidth: 5.0 }], []], version: 5
}
add_file.('with an update and all kinds of settings', JSON.generate(all_settings))
add_file.('of version 3 with an update', JSON.generate({ **all_settings, version: 3 }))
add_file.('of version 3 with an update, without a backup', JSON.generate({ **all_settings, version: 3 }), files: { 'settings.json.v3.bak/x' => file('') })
add_file.('without a version but with an update', JSON.generate({ lines: old_line, updatemessage: update }))
add_file.('with only an update', JSON.generate({ updatemessage: update }))
add_file.('with an update and nothing to show', JSON.generate({ version: 4, lines: [[]], updatemessage: update }))
add_file.('with an update and an invalid value', JSON.generate({ **one_item, updatemessage: update, colorLevel: 9 }))
[{ method: 'self-managed' }, { method: 'unknown', packageManager: 'bun', x: 1 }, { packageManager: 'npm', installedVersion: '1', method: 'auto-update' }].each { |installation| add_file.("with an update and installation #{installation}", JSON.generate({ **one_item, updatemessage: update, installation: })) }
%w[enabled separators separatorInvertBackground startCaps endCaps autoAlign].zip([true, ['x'], [true], ['a'], [], true]) { |key, value| add_file.("with an update and powerline.#{key}", JSON.generate({ **one_item, updatemessage: update, powerline: { key => value } })) }

# Each save also brings the hooks in Claude Code's settings up to date
add_hooks = lambda do |name, claude, lines: [[{ id: '1', type: 'skills' }, { id: '2', type: 'skills' }]], files: {}|
  add_file.("with an update and Claude settings #{name}", JSON.generate({ version: 4, lines:, updatemessage: update }), files: { '.claude/settings.json' => file(claude), **files })
end
ours = { _tag: 'ccstatusline-managed', matcher: 'Skill', hooks: [{ type: 'command', command: 'old --hook' }] }
older = ->(*commands, **entry) { { **entry, hooks: commands.map { { type: 'command', command: _1 } } } }
used = 'ccstatusline --config {home}/settings.json'
status_line = ->(command) { { statusLine: { type: 'command', command:, padding: 0 } } }
mixed = {
  PreToolUse: [ours, older.('keep'), older.('npx ccstatusline --hook'), older.('npx ccstatusline --hook', 'keep', matcher: 'Skill')], Stop: [ours], Empty: [],
  UserPromptSubmit: [older.('ccstatusline --hooks'), older.("ccstatusline --hook\tx"), older.(), { matcher: 'x' }, 'x', nil, [], { hooks: 'x' }, { hooks: [nil, 5, { command: 5 }] }], Odd: 'x', Nothing: nil
}
[used, 'ccstatusline', 'bash ~/.claude/statusline.sh', "npx -y ccstatusline@latest --config '{home}/settings.json'", 'ccstatusline --config ~/settings.json', 'ccstatusline --config "$HOME/x/../settings.json"', 'ccstatusline --config ${HOME}/other.json', 'ccstatusline --config', 'ccstatusline --config --x',
 "bash -c 'head -1 | ccstatusline --config {home}/settings.json'", nil, 5, ''].each do |command|
  add_hooks.("with the command #{command.inspect}", { a: 1, **status_line.(command), hooks: mixed, z: 2.0 })
  add_hooks.("with the command #{command.inspect} and no hooks", status_line.(command))
end
add_hooks.('without skills', { hooks: mixed, **status_line.(used) }, lines: [[{ id: '1', type: 'model' }]])
add_hooks.('with only our hooks, without skills', { hooks: { Stop: [ours] }, **status_line.(used) }, lines: [[{ id: '1', type: 'model' }]])
add_hooks.('with an older backup', status_line.(used), files: { '.claude/settings.json.bak' => file('x') })
add_hooks.('whose backup fails', status_line.(used), files: { '.claude/settings.json.bak/x' => file('') })
['{', '', 'null', '{}', '{"statusLine":null}', '{"statusLine":"x"}', '{"hooks":null}', "\uFEFF{}"].each { |text| add_hooks.("of #{text.inspect}", text) }
[nil, {}, { PreToolUse: nil }, { PreToolUse: [] }, { PreToolUse: 'x' }, { PreToolUse: {} }].each { |hooks| add_hooks.("with hooks #{hooks.inspect}", { hooks:, **status_line.(used) }) }
add_file.('of version 3 with an update, without a backup, and skills', JSON.generate({ version: 3, lines: [[{ id: '1', type: 'skills' }]], updatemessage: update }), files: { 'settings.json.v3.bak/x' => file(''), '.claude/settings.json' => file(status_line.(used)) })

# The first two versions, which get a message about an update. The first has no version
first = { lines: [[{ type: 'model', color: 'cyan', id: 'a', x: 1 }, { type: 'separator', id: 'b' }, { type: 'git-branch', id: 'c', metadata: { hideNoGit: 'true' } }, { type: 'skills', id: 'd' }], []], flexMode: 'full', items: [], globalBold: true, defaultPadding: ' ', colorLevel: 3.0 }
[{}, { version: 1 }, { version: 1.0 }, { version: 2 }].each do |version|
  label = version.empty? ? '1 without its number' : version[:version]
  [{}, { defaultSeparator: '|' }, { defaultSeparator: '' }, { defaultSeparator: 5 }, { colorLevel: 'x' }, { colorLevel: 9 }, { globalBold: 1, defaultPadding: nil }, { lines: [] }, { lines: 42 }, { lines: nil }, { lines: [5, [5, nil, [], { type: 5 }, { type: 'model' }]] },
   { lines: [[{ type: 'model', id: 'a', color: 5 }]] }, { inheritSeparatorColors: true, overrideForegroundColor: 'red', overrideBackgroundColor: 'blue' }].each do |change|
    add_file.("of version #{label} with #{change}", JSON.generate({ **first, **change, **version }), files: { '.claude/settings.json' => file(status_line.(used)) })
  end
  add_file.("of version #{label} without lines", JSON.generate({ colorLevel: 1, **version }))
  add_file.("of version #{label} without a backup", JSON.generate({ **first, **version }), files: { 'settings.json.v1.bak/x' => file(''), 'settings.json.v2.bak/x' => file('') })
end
[1, 2].each { |version| add_file.("of version #{version} with later settings", JSON.generate({ **all_settings, version: })) }
[{}, { items: [], colors: {} }].each { |settings| add_file.("of only #{settings}", JSON.generate(settings)) }

# The email address of the account, of the login or else of the last one
email = { type: 'claude-account-email' }
email_lines = [[email, sep, version], [email.merge(rawValue: true)], [email.merge(metadata: { label: 'A ' })]]
last_login = ->(address, path = '.claude.json') { { path => file({ oauthAccount: { emailAddress: address } }) } }
own_email = ->(content) { { '.cache/ccstatusline/account-email-{sha16:refresh}.json' => file(content) } }
all_emails = ->(content) { { '.cache/ccstatusline/account-email.json' => file(content) } }
known = { tokenHash: '{sha16:refresh}', email: 'now@example.com' }
other_login = { tokenHash: 'x', email: 'x@example.com' }
{
  'without a login' => {}, 'of the last login' => last_login.('last@example.com'), 'of an empty last login' => last_login.(''), 'of a last login that is no text' => last_login.(5),
  'of a malformed last login' => { '.claude.json' => file('{') }, 'of no last account' => { '.claude.json' => file({ oauthAccount: nil }) }, 'in Japanese' => last_login.("日本\e[31m@例え.jp"),
  'kept' => { **LOGIN, **own_email.(known), **last_login.('last@example.com') }, 'kept by an older version' => { **LOGIN, **all_emails.([other_login, known]) },
  'kept by both' => { **LOGIN, **own_email.(known), **all_emails.([{ **known, email: 'old@example.com' }]) },
  'kept for another login' => { **LOGIN, **own_email.(other_login), **last_login.('last@example.com') }, 'kept empty' => { **LOGIN, **own_email.({ **known, email: '' }), **all_emails.([known]) },
  'kept malformed' => { **LOGIN, **own_email.([known]), **all_emails.([known, 5]) },
  'held off' => { **LOGIN, **last_login.('last@example.com'), '.cache/ccstatusline/account-email-{sha16:refresh}.lock' => file('{"blockedUntil":"{now+20}","tokenHash":"{sha16:refresh}","kept":1}') },
  'being asked for' => { **LOGIN, '.cache/ccstatusline/account-email-{sha16:refresh}.inflight' => file('{"owner":"x","expiresAt":"{now+20}"}') },
  'with the API out of reach' => { **LOGIN, **last_login.('last@example.com') },
  'with a login known to be missing' => { **LOGIN, **last_login.('last@example.com'), **without_login({ blockedUntil: '{now+20}', source: '[null,"{home}/.claude"]' }) }
}.each { |name, files| add_usage "claude-account-email #{name}", email_lines, files: }
add_usage 'claude-account-email in a configured directory', email_lines, files: { **last_login.('last@example.com'), **last_login.('other@example.com', 'other/.claude.json') }, env: { 'CLAUDE_CONFIG_DIR' => '{home}/other' }
add_usage 'claude-account-email missing in a configured directory', email_lines, files: { **last_login.('last@example.com'), 'other/x' => file('') }, env: { 'CLAUDE_CONFIG_DIR' => '{home}/other' }
add_usage 'claude-account-email beside the usage', [[email, sep, weekly], [email]], files: { **LOGIN, **own_email.(known), **cached(weeklyUsage: 5) }
add_usage 'claude-account-email beside the usage without a login', [[email, sep, weekly]], files: last_login.('last@example.com')
add_usage 'claude-account-email of a login in the keychain', email_lines, files: { **own_email.(known), **last_login.('last@example.com') }, security: "echo '#{login}'"
add_usage 'claude-account-email beside the usage, of a login in the keychain', [[email, sep, weekly]], files: { **own_email.(known), **cached }, security: "echo '#{login}'"
add_usage 'claude-account-email beside the spending of today', [[email, sep, extra.('today')]], files: { **extra_cache.(0, **on_extra), **account, **own_email.(known), **daily.('account:a': spend_record.(5990, 10_000)) }
add_power.call 'claude-account-email', [[email, version]], columns: 60

# Whether Claude is up, from the cache of its status page
claude = ->(**metadata) { { type: 'claude-status', metadata: metadata.transform_values(&:to_s) } }
strip = claude.(history: true)
status_lines = [[claude.(), sep, version], [claude.().merge(rawValue: true)], [claude.(label: 'C ')], [claude.(linkToStatusPage: true)], [strip, sep, version], [strip.merge(rawValue: true)],
                [claude.(history: true, linkToStatusPage: true, label: 'C ')], [strip.merge(color: 'red', backgroundColor: 'bgBlue', bold: true)], [strip.merge(dim: true)], *[5, 12, 14].map { |maxWidth| [strip.merge(maxWidth:), version] }]
plain_lines = status_lines.first(4)
incident = ->(impact, from, to = nil) { %({"impact":"#{impact}","startMs":#{ms.(-from)},"endMs":#{to ? ms.(-to) : 'null'}}) }
page = lambda do |indicator, incidents = nil, age: 10, queried: true, **rest|
  { '.cache/ccstatusline/claude-status.json' => file(%({"fetchedAt":#{ms.(-age)},"indicator":#{JSON.generate(indicator)},"incidents":#{incidents ? "[#{incidents.join(',')}]" : 'null'},"incidentsQueried":#{queried}}), **rest) }
end
hour = 3600
seen = [incident.('minor', 13 * hour, 8 * hour), incident.('major', 4 * hour), incident.('critical', 40 * hour, 39 * hour), incident.('minor', 41 * hour, 32 * hour)]
['none', 'minor', 'major', 'critical', 'maintenance', 'strange', '', "a\e[31mb 日本", nil].each { |indicator| add_usage "claude-status #{indicator.inspect}", status_lines, files: page.(indicator, seen) }
[0, 1, 3].each { |colorLevel| %w[none major critical maintenance].each { |indicator| add_usage "claude-status #{indicator} at color level #{colorLevel}", status_lines, files: page.(indicator, seen), colorLevel: } }
add_usage 'claude-status overridden', status_lines, files: page.('minor', seen), overrideForegroundColor: 'green', overrideBackgroundColor: 'bgBlue', globalBold: true
add_usage 'claude-status in a gradient', status_lines, files: page.('minor', seen), overrideForegroundColor: 'gradient:ff0000,0000ff', defaultPadding: ' '
{ 'no incidents' => [], 'an incident ahead' => [incident.('major', -hour)], 'an old incident' => [incident.('major', 99 * hour, 49 * hour)], 'an endless incident' => [incident.('critical', 99 * hour)], 'an incident that ended before it began' => [incident.('major', hour, 9 * hour)],
  'an unknown impact' => [incident.('none', hour)], 'an incident without an end' => ['{"impact":"minor","startMs":1}'], 'an incident that is no object' => ['["minor",1,2]'], 'an incident with more' => ['{"impact":"minor","startMs":1,"endMs":null,"x":1}'] }.each { |name, incidents| add_usage "claude-status with #{name}", status_lines.first(6), files: page.('none', incidents) }
[200, 400, 3000, 4000, -200, -400, -4000].each { |age| add_usage "claude-status of #{age} seconds ago", status_lines.first(6), files: page.('minor', seen, age:) }
add_usage 'claude-status without incidents asked for', status_lines.first(6), files: page.('minor', queried: false)
add_usage 'claude-status without incidents needed', plain_lines, files: page.('minor', queried: false)
add_usage 'claude-status with the page out of reach', status_lines
['{', '[]', '{}', '{"fetchedAt":"x","incidentsQueried":true}'].each { |content| add_usage "claude-status from a cache of #{content}", plain_lines, files: { '.cache/ccstatusline/claude-status.json' => file(content) } }
[0, 20, 60, -20, -60].each do |age|
  add_usage "claude-status #{age} seconds after a failure", plain_lines, files: { **page.('minor', age: 400), '.cache/ccstatusline/claude-status.lock' => file('old', age) }
  add_usage "claude-status asked for #{age} seconds ago", plain_lines, files: { **page.('minor', age: 400), '.cache/ccstatusline/claude-status.inflight/x' => file('', age) }
end
add_usage 'claude-status asked for by a file', plain_lines, files: { '.cache/ccstatusline/claude-status.inflight' => file('') }
%w[none major].each do |indicator|
  on_page = { input: { version: '1' }, files: page.(indicator, seen), env: { 'COLUMNS' => '60' } }
  add "powerline claude-status #{indicator}", status_lines, **on_page, powerline: { enabled: true }
  add "powerline claude-status #{indicator}, in a theme", status_lines, **on_page, powerline: { enabled: true, theme: 'nord', autoAlign: true }
  add "powerline claude-status #{indicator}, overridden", status_lines, **on_page, powerline: { enabled: true }, overrideForegroundColor: 'gradient:ff0000,0000ff', globalBold: true
end

# jj
JJ_TEXTS = %w[jj-bookmarks jj-description jj-revision jj-root-dir jj-workspace].freeze
add_jj = lambda do |name, types, options, directory:, jj: 'installed'|
  add name, options.map { |o| types.flat_map { |type| [{ type:, **o }, sep] }[..-2] }, input: { cwd: "{root}/#{directory}" }, jj:
end
JJ_OPTIONS = [{}, { rawValue: true }, { metadata: { hide: 'no-jj' } }, { character: '@' }, { character: '' }].freeze
%w[jj-plain jj-plain/sub jj-empty jj-merge jj-remote jj-second jj-colocated jj-names outside main].each do |directory|
  add_jj.call "jj texts in #{directory}", JJ_TEXTS, JJ_OPTIONS, directory:
end
add_jj.call 'jj texts without jj', JJ_TEXTS, JJ_OPTIONS, directory: 'main', jj: false
add_jj.call 'jj texts minimalist', JJ_TEXTS, [{}], directory: 'jj-plain'
CASES.last[:settings][:minimalistMode] = true
add_jj.call 'jj texts styled', JJ_TEXTS, [{ color: 'red', bold: true }], directory: 'jj-merge'
JJ_COUNTS = %w[jj-changes jj-insertions jj-deletions].freeze
count_options = [{}, { rawValue: true }, { metadata: { hide: 'no-jj' } }, { metadata: { symbolInsertions: '▲', symbolDeletions: '' } }]
%w[jj-changes jj-plain jj-empty jj-merge outside].each { |directory| add_jj.call "jj counts in #{directory}", JJ_COUNTS, count_options, directory: }
add_jj.call 'jj counts without jj', JJ_COUNTS, count_options, directory: 'main', jj: false
add_jj.call 'every jj widget at once', JJ_TEXTS + JJ_COUNTS, [{}], directory: 'jj-changes'
%w[jj-colocated jj-plain].each { |directory| add "git-branch in #{directory}", [[branch, sep, branch]], input: { cwd: "{root}/#{directory}" }, jj: 'installed' }

# Pull and merge requests
def review(**options) = { type: 'git-review', **options }
def review_file(directory, checked_out, content, age = 0)
  { ".cache/ccstatusline/git-review/git-review-{sha16:{root}/#{directory}\0#{checked_out}}.json" => file(content, age) }
end
PULL = { number: 42, url: 'https://github.com/me/repo/pull/42', title: 'Example PR title', state: 'OPEN', reviewDecision: '', provider: 'gh' }.freeze
stored = ->(data, checks: true) { { version: 1, data:, checksQueried: checks } }
add_review = lambda do |name, content, directory: 'remotes-both', checked_out: 'branch:main', lines: nil|
  lines ||= [[review], [review(rawValue: true)], [review(metadata: { hide: 'status' })], [review(metadata: { hide: 'title' })], [review(metadata: { hide: 'no-data' }), version]]
  add "git-review #{name}", lines, input: { cwd: "{root}/#{directory}", version: '1' }, files: review_file(directory, checked_out, content)
end
add_review.call 'open', stored.call(PULL)
add_review.call 'by its old name', stored.call(PULL), lines: [[{ type: 'git-pr' }, sep, { type: 'git-pr', rawValue: true }]]
add_review.call 'styled', stored.call(PULL), lines: [[review(color: 'red', bold: true, backgroundColor: 'bgWhite'), sep, version]]
%w[OPEN MERGED CLOSED LOCKED other].product(['', 'APPROVED', 'CHANGES_REQUESTED', 'REVIEW_REQUIRED']).each do |state, decision|
  add_review.call "#{state} #{decision}", stored.call({ **PULL, state:, reviewDecision: decision }), lines: [[review]]
end
{ 'empty' => '', 'of 30 columns' => 'x' * 30, 'of 31 columns' => 'x' * 31, 'wide' => 'とても長い名前のプルリクエストの題です', 'with emoji' => "#{'x' * 28}👨‍👩‍👧‍👦yz",
  'with control sequences' => "\e[31mred\e[39m \e]52;c;AAAA\a\e[2Jtitle\nnext line which is long", 'with spaces' => ' a  b ' }.each do |name, title|
  add_review.call "title #{name}", stored.call({ **PULL, title: })
end
{ 'gitlab.com' => 'https://gitlab.com/o/r/-/merge_requests/3', 'an unknown host' => 'https://code.example/o/r/-/merge_requests/3', 'another path' => 'https://code.example/o/r/3',
  'unsafe characters' => "https://github.com/a b\a", 'nothing' => '' }.each do |name, url|
  [nil, 'gh', 'glab', 'other'].each do |provider|
    add_review.call "link to #{name} by #{provider.inspect}", stored.call({ **PULL, url:, provider: }.compact), lines: [[review]]
  end
end
[1.5, 0, -1].each { |number| add_review.call "number #{number}", stored.call({ **PULL, number: }), lines: [[review]] }
add_review.call 'missing', stored.call(nil)
add_review.call 'missing in an empty file', " \n"
add_review.call 'in an old file', PULL.except(:provider)
add_review.call 'missing on GitLab', stored.call(nil), directory: 'remote-url-36', checked_out: 'branch:unborn'
add_review.call 'on another branch', stored.call(PULL), directory: 'slash', checked_out: 'branch:feature/日本語#1'
add_review.call 'on a branch with the name of a tag', stored.call(PULL), directory: 'tagged', checked_out: 'branch:release'
add_review.call 'on another ref', stored.call(PULL), directory: 'other', checked_out: 'branch:refs/other/x'
add_review.call 'on a detached HEAD', stored.call(PULL), directory: 'detached', checked_out: 'head:80fe94c'
[nil, 'no-git', 'no-data'].each do |hide|
  add "git-review outside a repository hiding #{hide.inspect}", [[review(metadata: { hide: }.compact), sep, version]], input: outside
end
# Looking for them, which goes on after the render
INSTALLED = '[ "$1" = --version ] && exit 0'
answering = ->(answer) { "#{INSTALLED}\ncat <<'END'\n#{answer.is_a?(String) ? answer : JSON.generate(answer)}\nEND" }
gh_pull = PULL.except(:provider)
gl_merge = { iid: 3, web_url: 'https://gitlab.com/o/r/-/merge_requests/3', title: 'Merge', state: 'opened', reviewDecision: 'x' }
add_lookup = lambda do |name, directory: 'remotes-both', checked_out: 'branch:main', known: nil, age: 60, lock: nil, **tools|
  files = known ? review_file(directory, checked_out, known, age) : {}
  files = files.merge(review_file(directory, checked_out, '', lock).transform_keys { "#{_1}.lock" }) if lock
  add "git-review looked up #{name}", [[review]], input: { cwd: "{root}/#{directory}" }, files:, tools:
end
add_lookup.call 'on GitHub', gh: answering.call(gh_pull)
add_lookup.call 'over an old answer', known: stored.call({ **PULL, number: 41 }), gh: answering.call(gh_pull)
add_lookup.call 'over an old answer from an older version', known: { **PULL, number: 41 }, gh: answering.call(gh_pull)
add_lookup.call 'over a broken file', known: '{', gh: answering.call(gh_pull)
add_lookup.call 'not at all with a current answer', known: stored.call(PULL, checks: false), age: 0, gh: answering.call(gh_pull)
add_lookup.call 'not at all during another lookup', lock: 0, gh: answering.call(gh_pull)
add_lookup.call 'after one that never ended', lock: 60, gh: answering.call(gh_pull)
{ 'fails' => "#{INSTALLED}\nexit 1", 'prints nothing' => INSTALLED, 'prints no JSON' => answering.call('{'), 'prints null' => answering.call('null'),
  'has no number' => answering.call(gh_pull.except(:number)), 'has no URL' => answering.call({ **gh_pull, url: 1 }), 'has nothing else' => answering.call(gh_pull.slice(:number, :url)),
  'has other types' => answering.call({ **gh_pull, title: 1, state: nil, reviewDecision: [] }), 'needs escapes' => answering.call({ **gh_pull, title: "\"\\\u0001\u007f\u2028<é🚀" }), 'is missing' => 'exit 127' }.each do |name, gh|
  add_lookup.call "when gh #{name}", gh: gh
end
add_lookup.call 'when gh fails, over an old answer', known: stored.call({ **PULL, number: 41 }), gh: "#{INSTALLED}\nexit 1"
add_lookup.call 'when gh fails, over an old answer without a review', known: stored.call(nil), gh: "#{INSTALLED}\nexit 1"
# What only the fork has
pinned = "#{INSTALLED}\ncase \"$*\" in *--repo*) ;; *) exit 1 ;; esac\necho '#{JSON.generate(gh_pull)}'"
add_lookup.call 'in the fork', gh: pinned
add_lookup.call 'in the fork on a detached HEAD', directory: 'detached', checked_out: 'head:80fe94c', gh: pinned
add_lookup.call 'in the fork on another branch', directory: 'review-branch', checked_out: 'branch:--web', gh: pinned
add_lookup.call 'without a remote', directory: 'main', gh: "#{INSTALLED}\nexit 1", glab: answering.call(gl_merge)
%w[opened closed merged locked other].each do |state|
  add_lookup.call "on GitLab #{state}", directory: 'review-gitlab', glab: answering.call({ **gl_merge, state: })
end
add_lookup.call 'on GitLab in the fork', directory: 'review-gitlab', glab: "#{INSTALLED}\ncase \"$*\" in *--repo*) ;; *) exit 1 ;; esac\necho '#{JSON.generate(gl_merge)}'"
logged_in = "[ \"$1\" = auth ] && exit 0"
fails = "#{INSTALLED}\n[ \"$1\" = auth ] && exit 0\nexit 1"
{ 'neither' => {}, 'gh' => { gh: "#{logged_in}\n#{answering.call(gh_pull)}" }, 'glab' => { glab: "#{logged_in}\n#{answering.call(gl_merge)}" },
  'both' => { gh: "#{logged_in}\n#{answering.call(gh_pull)}", glab: "#{logged_in}\n#{answering.call(gl_merge)}" }, 'both, of which one fails' => { gh: "#{logged_in}\n#{answering.call(gh_pull)}", glab: fails } }.each do |name, tools|
  add_lookup.call "on an unknown host logged in to #{name}", directory: 'review-port', ssh: 'exit 1', **tools
end
{ 'github' => "echo user git\necho 'HostName  SSH.GitHub.com '", 'gitlab' => "printf 'hostname gitlab.example\\r\\nhostname github.com\\r\\n'", 'itself' => 'echo hostname work', 'nothing' => 'exit 1' }.each do |name, ssh|
  add_lookup.call "through an SSH name for #{name}", directory: 'review-ssh', ssh:, gh: pinned, glab: "#{INSTALLED}\nexit 1"
end
add_lookup.call 'with config in the environment', gh: answering.call(gh_pull)
CASES.last[:env] = { 'GIT_CONFIG_COUNT' => '1', 'GIT_CONFIG_KEY_0' => 'x.y', 'GIT_CONFIG_VALUE_0' => 'z' }
# CI
def ci(**options) = { type: 'git-ci-status', **options }
checked = ->(state, failing, pending, success) { { **PULL, checks: { state:, failing:, pending:, success: } } }
CI_LINES = [[ci], [ci(rawValue: true)], [ci(metadata: { hide: 'no-data' }), version], [ci(metadata: { hide: 'no-git' }), version]].freeze
{ 'failing' => checked.call('failing', 1, 1, 5), 'only failing' => checked.call('failing', 2, 0, 0), 'pending' => checked.call('pending', 0, 3, 1), 'passing' => checked.call('passing', 0, 0, 12),
  'skipped' => checked.call('passing', 0, 0, 0), 'none' => PULL, 'without a pull request' => nil }.each do |name, data|
  add_review.call "and CI #{name}", stored.call(data), lines: CI_LINES
end
add_review.call 'and CI in an old file', checked.call('failing', 1, 0, 0), lines: CI_LINES
add 'git-ci-status outside a repository', CI_LINES, input: outside
add_review.call 'and CI together', stored.call(checked.call('pending', 0, 1, 2)), lines: [[review, sep, ci(color: 'red', bold: true)]]
add_ci = lambda do |name, known: nil, age: 60, lines: [[review], [ci]], directory: 'remotes-both', **tools|
  add "git-ci-status looked up #{name}", lines, input: { cwd: "{root}/#{directory}" }, files: (known ? review_file(directory, 'branch:main', known, age) : {}), tools:
end
run = ->(status, conclusion = nil) { { __typename: 'CheckRun', status:, conclusion: }.compact }
{ 'passing' => [run.call('COMPLETED', 'SUCCESS'), { state: 'SUCCESS' }], 'failing' => %w[FAILURE CANCELLED TIMED_OUT ACTION_REQUIRED].map { run.call('COMPLETED', _1) } + [{ state: 'ERROR' }, { state: 'FAILURE' }, run.call('QUEUED')],
  'pending' => [run.call('IN_PROGRESS', ''), { state: 'PENDING' }, { state: 'EXPECTED' }, run.call('COMPLETED', 'SUCCESS')], 'skipped' => %w[NEUTRAL SKIPPED].map { run.call('COMPLETED', _1) },
  'in lower case' => [run.call('completed', 'success'), { state: 'pending' }], 'odd' => [nil, 1, 'x', [], {}, { status: 1, state: 'SUCCESS' }, run.call('COMPLETED')], 'of no use' => [nil, 1], 'missing' => [], 'not a list' => {} }.each do |name, rollup|
  add_ci.call name, gh: answering.call({ **gh_pull, statusCheckRollup: rollup })
end
add_ci.call 'without a git-review', lines: [[ci]], gh: answering.call({ **gh_pull, statusCheckRollup: [{ state: 'SUCCESS' }] })
# Not when gh fails otherwise: the original then asks again without checks
add_ci.call 'when gh may not read checks', gh: "#{INSTALLED}\ncase \"$*\" in *statusCheckRollup*) echo 'Resource not accessible by integration' >&2; exit 1 ;; esac\necho '#{JSON.generate(gh_pull)}'"
add_ci.call 'when gh prints no JSON', gh: answering.call('{')
add_ci.call 'over a current answer that lacks them', known: stored.call(PULL, checks: false), age: 0, gh: answering.call({ **gh_pull, statusCheckRollup: [{ state: 'SUCCESS' }] })
add_ci.call 'over a current answer from an older version', known: PULL, age: 0, gh: answering.call({ **gh_pull, statusCheckRollup: [{ state: 'SUCCESS' }] })
add_ci.call 'not at all with a current answer', known: stored.call(PULL), age: 0, gh: answering.call(gh_pull)
add_ci.call 'not at all without a pull request', known: stored.call(nil, checks: false), age: 0, gh: answering.call(gh_pull)
add_ci.call 'on GitLab', directory: 'review-gitlab', glab: answering.call({ **gl_merge, statusCheckRollup: [{ state: 'SUCCESS' }] })
add 'powerline git-review', [[review, version]], input: in_main, files: review_file('main', 'branch:main', stored.call(PULL)), env: { 'COLUMNS' => '60' }, powerline: { enabled: true, separators: ["\uE0B0"] }

# Where the login is
profile = { 'CLAUDE_CONFIG_DIR' => '{home}/profile' }
add_cached 'in a profile without a login', env: profile, files: { **LOGIN, **cached }
add_cached 'in a profile', env: profile, files: { 'profile/.credentials.json' => file(login), **cached(directory: '{home}/profile') }
add_cached 'in a profile whose path is not plain', env: { 'CLAUDE_CONFIG_DIR' => '{home}/x/../profile/' }, files: { 'profile/.credentials.json' => file(login), **cached(directory: '{home}/profile') }
add_cached 'in a profile that is a file', env: { 'CLAUDE_CONFIG_DIR' => '{home}/profile' }, files: { **LOGIN, **cached, 'profile' => file('') }
add_cached 'in an empty profile', env: { 'CLAUDE_CONFIG_DIR' => '' }, files: { **LOGIN, **cached }
add_cached 'in a profile with a plain keychain service', env: { **profile, 'CLAUDE_SECURESTORAGE_CONFIG_DIR' => '' }, files: { 'profile/.credentials.json' => file(login), **cached(directory: '{home}/profile') }
add_cached 'in a profile with a Japanese name', env: { 'CLAUDE_CONFIG_DIR' => '{home}/設定ガ' }, files: cached(directory: '{home}/設定ガ')
add_cached 'in a profile of the keychain', env: profile, files: cached(directory: '{home}/profile'), security: <<~SH
  [ "$3" = 'Claude Code-credentials-{sha8:{home}/profile}' ] || exit 44
  echo '#{login}'
SH
add_cached 'in the keychain', files: { **cached, '.claude/.credentials.json' => file(login('other', 'other')) }, security: "echo '#{login}'"
add_cached "in the user's own item of the keychain", files: cached, security: "[ \"$4\" = -a ] && echo '#{login}' || echo '{\"mcpOAuth\":{}}'"
add_cached 'in another service of the keychain', files: cached, security: <<~SH
  case "$*" in
  dump-keychain) cat <<'END'
  keychain: "/k"
      "svce"<blob>="Claude Code-credentials-a"
      "mdat"<timedate>=0x32303234303130313031303130315A00  "20240101010101Z\\000"
  keychain: "/k"
      "svce"<blob>="Claude Code-credentials"
  keychain: "/k"
      "svce"<blob>="Claude Code-credentials-none"
  keychain: "/k"
      "svce"<blob>="Claude Code-credentials-b"
      "mdat"<timedate>="20240201010101Z\\000"
  END
  ;;
  *-credentials-a*) echo '#{login}' ;;
  *) exit 44 ;;
  esac
SH
add_cached 'in a keychain too large to dump', files: { **LOGIN, **cached }, security: '[ "$1" = dump-keychain ] && head -c 8388609 /dev/zero || exit 44'
add_cached 'in a large keychain', files: cached, security: <<~SH
  case "$*" in
  dump-keychain) head -c 4194304 /dev/zero; printf '\\nkeychain: x\\n"svce"<blob>="Claude Code-credentials-a"\\n' ;;
  *-credentials-a*) echo '#{login}' ;;
  *) exit 44 ;;
  esac
SH

version = Open3.capture2('node', DIST, '--version', stdin_data: '').first.strip
cases = Dir.mktmpdir do |directory|
  root = File.join(directory, 'root')
  Dir.mkdir(root)
  env = { 'COLUMNS' => '500', 'CCSTATUSLINE_WIDTH' => nil,
          'CCSTATUSLINE_CONTEXT_WINDOW_SIZE' => nil, 'CCSTATUSLINE_CONTEXT_SIZE_FALLBACK' => nil,
          'CLAUDE_AUTOCOMPACT_PCT_OVERRIDE' => nil, 'CLAUDE_CODE_AUTO_COMPACT_WINDOW' => nil, 'DISABLE_AUTO_COMPACT' => nil, 'DISABLE_COMPACT' => nil,
          'CLAUDE_CONFIG_DIR' => nil, 'CLAUDE_SECURESTORAGE_CONFIG_DIR' => nil,
          'HTTPS_PROXY' => 'http://127.0.0.1:1', 'NO_PROXY' => nil, 'no_proxy' => nil, 'GIT_CONFIG_GLOBAL' => '/dev/null', 'GIT_CONFIG_NOSYSTEM' => '1' }
  system(env, 'sh', REPOSITORIES, root, exception: true)
  # Its own variables, as several threads run it
  record = lambda do |c, i; settings, saved|
    # A home per case, so that none reads what another cached
    home = File.join(directory, "home#{i}")
    stubs = File.join(home, 'stubs')
    FileUtils.mkdir_p(stubs)
    script = at_run_time(c[:security] || 'exit 44', root, home)
    File.write("#{stubs}/security", %(#!/bin/sh\necho "$*" >> "$HOME/security.log"\n#{script}\n), perm: 0o755)
    { gh: 'exit 1', glab: 'exit 1', ssh: 'exit 1', **(c[:tools] || {}) }.each do |program, body|
      File.write("#{stubs}/#{program}", %(#!/bin/sh\necho "#{program} $* [$GIT_CONFIG_COUNT]" >> "$HOME/tools.log"\n#{body}\n), perm: 0o755)
    end
    (c[:files] || {}).each do |path, file|
      path = File.join(home, at_run_time(path, root, home))
      FileUtils.mkdir_p(File.dirname(path))
      File.write(path, at_run_time(file[:content], root, home))
      File.utime(Time.now, Time.now - file[:age], path)
    end
    path = [("#{root}/bin" if c[:jj] == true), stubs, ENV['PATH']].compact.join(':')
    File.write("#{stubs}/jj", "#!/bin/sh\nexit 1\n", perm: 0o755) unless c[:jj] == 'installed'
    case_env = (c[:env] || {}).transform_values { at_run_time(_1, root, home) }
    config = File.join(home, 'settings.json')
    settings = c[:settings].is_a?(Hash) ? JSON.generate(c[:settings]) : c[:settings]
    File.write(config, settings) if settings
    File.write("#{home}/transcript.jsonl", at_run_time(c[:transcript], root, home)) if c[:transcript]
    stdout, _stderr, status = Open3.capture3(env.merge(case_env, 'HOME' => home, 'PATH' => path, 'JJ_CONFIG' => "#{root}/jj.toml"), 'node', DIST, '--config', config, *c[:args],
                                             stdin_data: at_run_time(c[:input], root, home))
    saved = Dir["#{config}*"].select { File.file?(_1) }.sort.map { [File.basename(_1), File.read(_1)] }
    saved.delete(['settings.json', settings])
    # Converting version 1 makes up IDs
    saved.each { _1[1] = _1[1].gsub(/"id": "\h{8}-\h{4}-4\h{3}-\h{4}-\h{12}"/, '"id": "{uuid}"') }
    before = c.dig(:files, '.claude/settings.json')&.then { at_run_time(_1[:content], root, home) }
    Dir["#{home}/.claude/settings.json*"].select { File.file?(_1) }.sort.each do |path|
      content = File.read(path)
      saved << [".claude/#{File.basename(path)}", content.gsub(home, '{home}')] if content != before || path.end_with?('.bak')
    end
    log = "#{home}/security.log"
    security_calls = File.exist?(log) ? File.readlines(log, chomp: true) : []
    security_calls.map! { _1.sub(" -a #{Etc.getpwuid.name} ", ' -a {user} ').sub(SERVICE_HASH, 'H') }
    locks = Dir["#{home}/.cache/ccstatusline/*.lock"].map do |path|
      [File.basename(path).split('.', 2).last, File.read(path).gsub(home, '{home}').sub(SERVICE_HASH, 'H').sub(/("blockedUntil":)\d+/, '\1N')]
    end.sort
    # git prints paths with their links resolved
    stdout = stdout.force_encoding('UTF-8').gsub(File.realpath(root), '{root}')
    skills = Dir["#{home}/.cache/ccstatusline/skills/*"].map { [File.basename(_1), File.read(_1).gsub(/"timestamp":"[^"]{23}Z"/, '"timestamp":"T"')] }.sort
    if c[:tools]
      # The refresh goes on after the render. It removes its lock at the end
      is_held = c[:files]&.any? { |path, file| path.end_with?('.lock') && file[:age] <= 30 }
      deadline = Time.now + 15
      sleep 0.01 while !is_held && Dir["#{home}/.cache/ccstatusline/git-review/*.lock"].any? && Time.now < deadline
      calls = File.exist?("#{home}/tools.log") ? File.readlines("#{home}/tools.log", chomp: true) : []
      calls.map! { _1.gsub(root, '{root}') }
      review = { calls:, files: Dir["#{home}/.cache/ccstatusline/git-review/*"].map { [File.basename(_1).split('.', 2).last, File.read(_1)] }.sort }
    end
    { **c, stdout:, success: status.success?, security_calls:, locks:, skills: (skills if skills.any?), review:, saved: (saved if saved.any?) }.compact
  end

  queue = Queue.new(CASES.each_with_index.to_a).close
  workers = Array.new(4) do
    Thread.new do
      results = {}
      while (c, i = queue.pop)
        results[i] = record.call(c, i)
      end
      results
    end
  end
  workers.map(&:value).reduce(:merge).sort.map(&:last)
end
File.write(OUTPUT, JSON.pretty_generate(ccstatusline: version, cases:) + "\n")
puts "ccstatusline #{version}: #{cases.size} cases recorded (#{cases.count { !_1[:success] }} exit with an error)"
