# Writes the coverage as Markdown, for a pull request and the summary of a run.
#
# From the root of the repository:
# ruby scripts/coverage_summary.rb <report of cargo llvm-cov --json --summary-only> [changed file]...

require "json"

KINDS = { "Lines" => "lines", "Functions" => "functions", "Regions" => "regions" }.freeze
LOWEST = 10

def percent(files, kind)
  counts = files.map { |file| file["summary"][kind] }
  count = counts.sum { |c| c["count"] }
  return if count.zero?

  # Down, so that 100% means all of it
  (counts.sum { |c| c["covered"] } * 1000 / count) / 10.0
end

def light(percent)
  case percent
  when 90.. then "🟢"
  when 75.. then "🟡"
  else "🔴"
  end
end

def cell(percent)
  percent ? "#{light(percent)} #{percent}%" : "–"
end

def table(title, rows)
  head = "| #{title} | #{KINDS.keys.join(' | ')} |\n|:--|#{'--:|' * KINDS.size}\n"
  head + rows.map { |name, files|
    "| #{name} | #{KINDS.values.map { |kind| cell(percent(files, kind)) }.join(' | ')} |\n"
  }.join
end

def by_file(files)
  files.map { |file| ["`#{file['name']}`", [file]] }
end

report, *changed = ARGV
files = JSON.parse(File.read(report))["data"][0]["files"].map do |file|
  file.merge("name" => file["filename"].delete_prefix("#{Dir.pwd}/"))
end

areas = files.group_by do |file|
  case file["name"]
  when %r{\Asrc/bin/} then "Configuration screen"
  when %r{\Asrc/widgets/} then "Widgets"
  else "Status line"
  end
end
total = percent(files, "lines")
color = { "🟢" => "2ea043", "🟡" => "d29922", "🔴" => "f85149" }[light(total)]

puts "## ![Coverage #{total}%](https://img.shields.io/badge/coverage-#{total}%25-#{color}?style=for-the-badge)"
puts
rows = ["Status line", "Widgets", "Configuration screen"].filter_map { |name| [name, areas[name]] if areas[name] }
puts table("", rows + [["**Total**", files]])

touched = files.select { |file| changed.include?(file["name"]) }
unless touched.empty?
  puts "\n### Changed files\n\n"
  puts table("File", by_file(touched))
end

lowest = files.select { |file| percent([file], "lines") }.min_by(LOWEST) { |file| percent([file], "lines") }
puts "\n<details>\n<summary>Lowest #{lowest.size} of #{files.size} files</summary>\n\n"
puts table("File", by_file(lowest))
puts "\n</details>"
