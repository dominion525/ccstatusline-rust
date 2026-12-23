# Writes src/width/table.rs: what the original's own code and Node's Unicode data
# say about each character, as far as its display width needs.
#
# Usage: ruby scripts/generate_width_table.rb <path to ccstatusline's dist directory>
require 'fileutils'
require 'open3'
require 'tmpdir'

DIST = File.expand_path(ARGV.fetch(0) { abort "usage: ruby #{$PROGRAM_NAME} <dist directory>" })
OUTPUT = File.expand_path('../src/width/table.rs', __dir__)

SCRIPT = <<~'JS'
  const { stringWidth, eastAsianWidth, emoji } = await import(process.argv[2]);
  const segmenter = new Intl.Segmenter();
  const flags = (code) => {
    const c = String.fromCodePoint(code);
    const mark = /\p{Mark}/u.test(c);
    return [
      ['ZERO', stringWidth(c) === 0],
      ['WIDE', eastAsianWidth(code) === 2],
      ['EMOJI', emoji().test(c)],
      ['EMOJI_PRESENTATION', /\p{Emoji_Presentation}/u.test(c)],
      ['PICTOGRAPHIC', /\p{Extended_Pictographic}/u.test(c)],
      ['MARK', mark],
      ['SEPARATE', mark && [...segmenter.segment('a' + c)].length > 1],
    ].filter(([, is]) => is).map(([name]) => name).join(' | ');
  };
  let start = 0, current = '';
  for (let code = 0x7f; code <= 0x110000; code++) {
    const next = code === 0x110000 || (code >= 0xd800 && code <= 0xdfff) ? '' : flags(code);
    if (next === current) continue;
    if (current) console.log(`    (0x${start.toString(16)}, 0x${(code - 1).toString(16)}, ${current}),`);
    [start, current] = [code, next];
  }
  const letters = [...'ABCDEFGHIJKLMNOPQRSTUVWXYZ'];
  const flag = (pair) => String.fromCodePoint(...[...pair].map((c) => c.charCodeAt(0) - 65 + 0x1f1e6));
  const flagged = letters.flatMap((a) => letters.map((b) => a + b)).filter((pair) => emoji().test(flag(pair)));
  console.log(flagged.join(' '));
  console.error(`Node ${process.version}, Unicode ${process.versions.unicode}`);
JS

rows, versions, status = Dir.mktmpdir do |directory|
  FileUtils.cp_r("#{DIST}/.", directory)
  chunk = Dir["#{directory}/*.js"].find { File.read(_1).include?('// src/utils/ansi.ts') }
  File.write(chunk, "\nexport { stringWidth, eastAsianWidth };\nexport const emoji = () => import_emoji_regex.default();\n", mode: 'a')
  Open3.capture3('node', '--input-type=module', '-', chunk, stdin_data: SCRIPT)
end
abort versions unless status.success?

*rows, flags = rows.lines(chomp: true)
FileUtils.mkdir_p(File.dirname(OUTPUT))
File.write(OUTPUT, <<~RUST)
  //! Written by scripts/generate_width_table.rb with #{versions.strip}.

  use super::{EMOJI, EMOJI_PRESENTATION, MARK, PICTOGRAPHIC, SEPARATE, WIDE, ZERO};

  /// First and last character of each range, and its flags. Characters in no range
  /// have none.
  #[rustfmt::skip]
  pub const RANGES: &[(u32, u32, u8)] = &[
  #{rows.join("\n")}
  ];

  /// The regions whose two letters make a flag.
  #[rustfmt::skip]
  pub const FLAGS: &str = "#{flags}";
RUST
puts "#{rows.size} ranges"
