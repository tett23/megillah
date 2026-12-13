require "uri"

inline_link = /\]\(\s*(?:<([^>\n]*)>|([^()\s]+))/
broken = false

ARGF.each_line do |line|
  line.scan(inline_link).each do |bracketed, bare|
    target = bracketed || bare
    next if target.empty? || target.start_with?("#", "/") || target.match?(/\A[a-z][a-z0-9+.-]*:/i)

    path = URI::DEFAULT_PARSER.unescape(target.split("#", 2).first)
    next if File.exist?(File.join(File.dirname(ARGF.filename), path))

    warn "#{ARGF.filename}:#{ARGF.file.lineno}: missing relative link target #{target}"
    broken = true
  end
end

exit 1 if broken
