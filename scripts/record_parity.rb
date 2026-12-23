# Records what the original ccstatusline prints for each case below, for
# tests/parity.rs to compare this port against byte for byte.
#
# {root} in an input stands for the directory that tests/fixtures/repositories.sh
# fills. A transcript is written to {root}/transcript.jsonl for its case, and a case with jj: true runs with that script's stand-in for jj.
#
# In an input or a transcript, "{now+60}" with its quotes stands for the time a
# minute from now in seconds since the Unix epoch, and {iso-60} for the time a
# minute ago in ISO 8601.
#
# The original never gets to real credentials or the network here: its `security`
# is a stand-in that finds nothing, and its proxy a closed port.
#
# Usage: ruby scripts/record_parity.rb <path to ccstatusline's dist/ccstatusline.js>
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

CASES = []
def at_run_time(text, root)
  now = Time.now
  text.gsub('{root}', root)
      .gsub(/"\{now([+-]\d+)\}"/) { (now.to_i + $1.to_i).to_s }
      .gsub(/\{iso([+-]\d+)\}/) { (now + $1.to_i).utc.iso8601(3) }
end

def add(name, lines, input: STATUS, jj: false, transcript: nil, **settings)
  lines = lines.map { |line| line.each_with_index.map { |item, i| { id: i.to_s, **item } } }
  CASES << { name:, settings: { version: 4, lines:, **settings }, input: input.is_a?(String) ? input : JSON.generate(input), jj:, transcript: }.compact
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
TRANSCRIPT = { transcript_path: '{root}/transcript.jsonl', context_window: { total_input_tokens: 1111 } }.freeze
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
  add "weekly-usage after #{name}", [[weekly]], input: { **limit(5), transcript_path: '{root}/transcript.jsonl' }, transcript:
end

version = Open3.capture2('node', DIST, '--version', stdin_data: '').first.strip
cases = Dir.mktmpdir do |directory|
  root = File.join(directory, 'root')
  Dir.mkdir(root)
  stubs = File.join(directory, 'stubs')
  Dir.mkdir(stubs)
  File.write("#{stubs}/security", "#!/bin/sh\nexit 44\n", perm: 0o755)
  env = { 'COLUMNS' => '500', 'CCSTATUSLINE_WIDTH' => nil,
          'CLAUDE_CONFIG_DIR' => nil, 'CLAUDE_SECURESTORAGE_CONFIG_DIR' => nil,
          'HTTPS_PROXY' => 'http://127.0.0.1:1', 'NO_PROXY' => nil, 'no_proxy' => nil, 'GIT_CONFIG_GLOBAL' => '/dev/null', 'GIT_CONFIG_NOSYSTEM' => '1' }
  system(env, 'sh', REPOSITORIES, root, exception: true)
  config = File.join(directory, 'settings.json')
  CASES.each_with_index.map do |c, i|
    # A home per case, so that none reads what another cached
    home = File.join(directory, "home#{i}")
    Dir.mkdir(home)
    path = [("#{root}/bin" if c[:jj]), stubs, ENV['PATH']].compact.join(':')
    File.write(config, JSON.generate(c[:settings]))
    File.write("#{root}/transcript.jsonl", at_run_time(c[:transcript], root)) if c[:transcript]
    stdout, _stderr, status = Open3.capture3(env.merge('HOME' => home, 'PATH' => path), 'node', DIST, '--config', config,
                                             stdin_data: at_run_time(c[:input], root))
    { **c, stdout: stdout.force_encoding('UTF-8'), success: status.success? }
  end
end
File.write(OUTPUT, JSON.pretty_generate(ccstatusline: version, cases:) + "\n")
puts "ccstatusline #{version}: #{cases.size} cases recorded (#{cases.count { !_1[:success] }} exit with an error)"
