# Points the Homebrew formula at a release: writes the version in the url of each
# archive, and the sha256 on the line after it.
#
#   ruby scripts/update_formula.rb <version> <directory of the archives> <formula>

require "digest"

TARGETS = %w[
  aarch64-apple-darwin
  x86_64-apple-darwin
  aarch64-unknown-linux-gnu
  x86_64-unknown-linux-gnu
].freeze
DOWNLOADS = "https://github.com/dominion525/ccstatusline-rust/releases/download"

version, archives, path = ARGV
abort "usage: update_formula.rb <version> <archives> <formula>" unless ARGV.size == 3
abort "not a version: #{version}" unless version.match?(/\A\d+\.\d+\.\d+\z/)

formula = File.read(path)
TARGETS.each do |target|
  archive = "ccstatusline-rust-#{target}.tar.xz"
  sha256 = Digest::SHA256.file(File.join(archives, archive)).hexdigest
  lines = %r{url "#{DOWNLOADS}/v[^/"]+/#{Regexp.escape(archive)}"(\n\s*)sha256 "\h{64}"}
  found = formula.scan(lines).size
  abort "#{archive}: found #{found} times in #{path}, not once" unless found == 1

  formula.sub!(lines) { %(url "#{DOWNLOADS}/v#{version}/#{archive}"#{$1}sha256 "#{sha256}") }
end
File.write(path, formula)
