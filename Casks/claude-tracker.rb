cask "claude-tracker" do
  arch arm: "aarch64", intel: "x86_64"

  version "1.2.0"
  sha256 arm:   "6501c44bca5677cfa8d035d707ac7258b6674a332329ac334d46550aa7599417",
         intel: "e9403cbf524266b3791da40e781473df8920dbadb38248412a64e8e23949951a"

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
