cask "folio" do
  arch arm: "aarch64", intel: "x64"

  version "0.1.50"
  sha256 arm:   "e6e6d080ba7540a59ed9d316108b55a858a58018ccea40c315990a80e24aa1e6",
         intel: "59cb91f5d146df178c3f90e2bd38c18400d6a125796a9fc045edb91f9c71684a"

  url "https://github.com/bkeetman/folio/releases/download/v#{version}/Folio_#{version}_#{arch}.dmg",
      verified: "github.com/bkeetman/folio/"
  name "Folio"
  desc "Calm, modern, desktop personal book library"
  homepage "https://github.com/bkeetman/folio"

  livecheck do
    url :url
    strategy :github_latest
  end

  app "Folio.app"

  zap trash: [
    "~/Library/Application Support/com.folio.app",
    "~/Library/Caches/com.folio.app",
    "~/Library/Logs/com.folio.app",
    "~/Library/Preferences/com.folio.app.plist",
    "~/Library/Saved Application State/com.folio.app.savedState",
  ]

  caveats <<~EOS
    Folio is currently distributed without Apple notarization.

    If macOS blocks the app after install, run:
      xattr -cr /Applications/Folio.app
  EOS
end
