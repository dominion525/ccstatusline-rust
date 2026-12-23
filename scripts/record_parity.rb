# Records what the original ccstatusline prints for each case below, for
# tests/parity.rs to compare this port against byte for byte.
#
# {root} in an input stands for the directory that tests/fixtures/repositories.sh
# fills, and a case with jj: true runs with that script's stand-in for jj.
#
# Usage: ruby scripts/record_parity.rb <path to ccstatusline's dist/ccstatusline.js>
require 'json'
require 'open3'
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
def sep(character = nil, **options) = { type: 'separator', character:, **options }.compact
# A widget no version knows, which renders nothing
def empty = { type: 'renders-nothing' }

CASES = []
def add(name, lines, input: STATUS, jj: false, **settings)
  lines = lines.map { |line| line.each_with_index.map { |item, i| { id: i.to_s, **item } } }
  CASES << { name:, settings: { version: 4, lines:, **settings }, input: input.is_a?(String) ? input : JSON.generate(input), jj: }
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

version = Open3.capture2('node', DIST, '--version', stdin_data: '').first.strip
cases = Dir.mktmpdir do |directory|
  root = File.join(directory, 'root')
  Dir.mkdir(root)
  env = { 'COLUMNS' => '500', 'CCSTATUSLINE_WIDTH' => nil, 'GIT_CONFIG_GLOBAL' => '/dev/null', 'GIT_CONFIG_NOSYSTEM' => '1' }
  system(env, 'sh', REPOSITORIES, root, exception: true)
  config = File.join(directory, 'settings.json')
  CASES.each_with_index.map do |c, i|
    # A home per case, so that none reads what another cached
    home = File.join(directory, "home#{i}")
    Dir.mkdir(home)
    path = c[:jj] ? "#{root}/bin:#{ENV['PATH']}" : ENV['PATH']
    File.write(config, JSON.generate(c[:settings]))
    stdout, _stderr, status = Open3.capture3(env.merge('HOME' => home, 'PATH' => path), 'node', DIST, '--config', config,
                                             stdin_data: c[:input].gsub('{root}', root))
    { **c, stdout: stdout.force_encoding('UTF-8'), success: status.success? }
  end
end
File.write(OUTPUT, JSON.pretty_generate(ccstatusline: version, cases:) + "\n")
puts "ccstatusline #{version}: #{cases.size} cases recorded (#{cases.count { !_1[:success] }} exit with an error)"
