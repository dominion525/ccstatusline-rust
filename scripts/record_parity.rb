# Records what the original ccstatusline prints for each case below, for
# tests/parity.rs to compare this port against byte for byte.
#
# Usage: ruby scripts/record_parity.rb <path to ccstatusline's dist/ccstatusline.js>
require 'json'
require 'open3'
require 'tmpdir'

DIST = File.expand_path(ARGV.fetch(0) { abort "usage: ruby #{$PROGRAM_NAME} <dist/ccstatusline.js>" })
OUTPUT = File.expand_path('../tests/fixtures/parity.json', __dir__)

STATUS = { model: { id: 'claude-opus-4-6[1m]', display_name: 'Opus 4.6 (1M context)' }, version: '2.1.80' }.freeze
COLORS = %w[black red green yellow blue magenta cyan white].flat_map { [_1, "bright#{_1.capitalize}"] }
BACKGROUNDS = COLORS.map { "bg#{_1[0].upcase}#{_1[1..]}" }

def model(**options) = { type: 'model', **options }
def version(**options) = { type: 'version', **options }
def sep(character = nil, **options) = { type: 'separator', character:, **options }.compact
# A widget no version knows, which renders nothing
def empty = { type: 'renders-nothing' }

CASES = []
def add(name, lines, input: STATUS, **settings)
  lines = lines.map { |line| line.each_with_index.map { |item, i| { id: i.to_s, **item } } }
  CASES << { name:, settings: { version: 4, lines:, **settings }, input: input.is_a?(String) ? input : JSON.generate(input) }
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

version = Open3.capture2('node', DIST, '--version', stdin_data: '').first.strip
cases = Dir.mktmpdir do |home|
  env = { 'HOME' => home, 'COLUMNS' => '500', 'CCSTATUSLINE_WIDTH' => nil }
  config = File.join(home, 'settings.json')
  CASES.map do |c|
    File.write(config, JSON.generate(c[:settings]))
    stdout, _stderr, status = Open3.capture3(env, 'node', DIST, '--config', config, stdin_data: c[:input])
    { **c, stdout: stdout.force_encoding('UTF-8'), success: status.success? }
  end
end
File.write(OUTPUT, JSON.pretty_generate(ccstatusline: version, cases:) + "\n")
puts "ccstatusline #{version}: #{cases.size} cases recorded (#{cases.count { !_1[:success] }} exit with an error)"
