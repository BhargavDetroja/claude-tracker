cask "claude-tracker" do
  arch arm: "aarch64", intel: "x86_64"

  version "1.1.0"
  sha256 arm:   "20417b1b39bb79f3215c4deb1a1650870b09d132abc5604df4b6fc95e73882c7",
         intel: "f5fb4abfc09dd4b7287243c3ca22ca00e58297097658960695f0c56e8ddfa640"

  url "https://github.com/BhargavDetroja/claude-tracker/releases/download/v#{version}/Claude.Tracker-#{version}-#{arch}.dmg"
  name "Claude Tracker"
  desc "Shows your Claude Code limits in the menu bar or as a floating mascot"
  homepage "https://github.com/BhargavDetroja/claude-tracker"

  depends_on macos: :monterey

  app "Claude Tracker.app"

  uninstall quit: "com.claudetracker.app"

  zap trash: "~/Library/Application Support/claude-tracker"

  caveats <<~EOS
    Apple has not checked this app, so macOS blocks it the first time.
    Open it once, then go to System Settings, Privacy & Security, and choose Open Anyway.

    Before you uninstall it, untick "Connect to Claude Code" and "Start at login" in its Settings.
  EOS
end
