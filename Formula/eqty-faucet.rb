class EqtyFaucet < Formula
  desc "Headless CPU proof-of-work client for the test-EQTY faucet"
  homepage "https://github.com/eqty-dao/faucet"
  version "0.1.4"
  license all_of: ["MIT", "LGPL-3.0-or-later"]
  on_macos do
    on_arm do
      url "https://github.com/eqty-dao/faucet/releases/download/v0.1.4/eqty-faucet-0.1.4-aarch64-apple-darwin.tar.gz"
      sha256 "bdb32605ee7f35126bc8c376a223808b6bfd3d4fe7ece36bde48e26ba8420c04"
    end
    on_intel do
      url "https://github.com/eqty-dao/faucet/releases/download/v0.1.4/eqty-faucet-0.1.4-x86_64-apple-darwin.tar.gz"
      sha256 "05b76221cb6789106dcf7c2deb2a8ee656bacc22fb107f42bb5e6f9fc029ef8d"
    end
  end
  on_linux do
    on_arm do
      url "https://github.com/eqty-dao/faucet/releases/download/v0.1.4/eqty-faucet-0.1.4-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "53c37172a13bfc2a0b92b11a2d47d1c34aaa0e76cba010eac82be2dc827e2862"
    end
    on_intel do
      url "https://github.com/eqty-dao/faucet/releases/download/v0.1.4/eqty-faucet-0.1.4-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "ea3f7dfc415210a41b7dcdef29dc0357ece461cf2b1a0314352397708e188d5d"
    end
  end

  def install
    bin.install "eqty-faucet"
    doc.install "LICENSE", "SOURCE.txt", "BUILD-INFO.json", "DEPENDENCIES.json", "third-party.md", "client.md"
    (share/"eqty-faucet/licenses").install Dir["licenses/*"]
  end

  test do
    assert_match "eqty-faucet 0.1.4", shell_output("#{bin}/eqty-faucet --version")
  end
end
