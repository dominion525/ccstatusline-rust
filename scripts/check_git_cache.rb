# Checks that the original ccstatusline and this port read each other's git
# cache: after one has rendered, the other must not start git at all.
#
# Usage: ruby scripts/check_git_cache.rb <ccstatusline's dist/ccstatusline.js> <this port's binary>
require 'json'
require 'open3'
require 'tmpdir'

abort "usage: ruby #{$PROGRAM_NAME} <dist/ccstatusline.js> <binary>" unless ARGV.size == 2
DIST, BINARY = ARGV.map { File.expand_path(_1) }
REPOSITORIES = File.expand_path('../tests/fixtures/repositories.sh', __dir__)
PROGRAMS = { 'original' => ['node', DIST], 'port' => [BINARY] }.freeze
DIRECTORIES = %w[main main/ main/sub main/sub/.. worktree unborn slash detached colocated].freeze
ROUNDS = 5

checks = 0
failures = []
Dir.mktmpdir do |directory|
  bin = File.join(directory, 'bin')
  log = File.join(directory, 'log')
  Dir.mkdir(bin)
  git = ENV['PATH'].split(':').map { File.join(_1, 'git') }.find { File.executable?(_1) }
  File.write(File.join(bin, 'git'), "#!/bin/sh\necho \"$*\" >> '#{log}'\nexec '#{git}' \"$@\"\n", perm: 0o755)
  config = File.join(directory, 'settings.json')
  File.write(config, JSON.generate(version: 4, gitCacheTtlSeconds: 60, lines: [[{ id: '1', type: 'git-branch' }]]))
  env = { 'COLUMNS' => '200', 'GIT_CONFIG_GLOBAL' => '/dev/null', 'GIT_CONFIG_NOSYSTEM' => '1' }

  # Every round has new files, and so new modification times
  ROUNDS.times do |round|
    root = File.join(directory, "root#{round}")
    Dir.mkdir(root)
    system(env, 'sh', REPOSITORIES, root, exception: true)
    PROGRAMS.keys.permutation(2).each do |writer, reader|
      home = File.join(directory, "home-#{round}-#{writer}")
      Dir.mkdir(home)
      DIRECTORIES.each do |name|
        render = lambda do |program|
          File.write(log, '')
          stdout, = Open3.capture2(env.merge('HOME' => home, 'PATH' => "#{bin}:#{ENV['PATH']}"), *PROGRAMS[program], '--config', config,
                                   stdin_data: JSON.generate(cwd: "#{root}/#{name}"))
          [stdout, File.readlines(log).size]
        end
        written, writer_starts = render.(writer)
        read, reader_starts = render.(reader)
        checks += 1
        next if writer_starts.positive? && reader_starts.zero? && written == read && !read.empty?

        failures << "#{name}: #{writer} started git #{writer_starts} times and printed #{written.inspect}, " \
                    "then #{reader} started it #{reader_starts} times and printed #{read.inspect}"
      end
    end
  end
end
puts "#{checks} checks, #{failures.size} failures", failures
exit failures.empty?
