class EqtyFaucet < Formula
  desc "Headless CPU proof-of-work client for the test-EQTY faucet"
  homepage "https://github.com/eqty-dao/faucet"
  version "0.1.3"
  license all_of: ["MIT", "LGPL-3.0-or-later"]
  on_macos do
    on_arm do
      url "https://github.com/eqty-dao/faucet/releases/download/v0.1.3/eqty-faucet-0.1.3-aarch64-apple-darwin.tar.gz"
      sha256 "99b6c8003ab2c94558c5eb44fcca75898e824e0d8f5b402434add67b167df990"
    end
    on_intel do
      url "https://github.com/eqty-dao/faucet/releases/download/v0.1.3/eqty-faucet-0.1.3-x86_64-apple-darwin.tar.gz"
      sha256 "5490ce704bf1a871e2eeb3502e6bbeaa806a299d2eb9d7ba6978e06f23bdf8af"
    end
  end
  on_linux do
    on_arm do
      url "https://github.com/eqty-dao/faucet/releases/download/v0.1.3/eqty-faucet-0.1.3-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "a18f1b3ac179b0a3f676eeb2aad0da8cbf9c154d5d4a12fe6b55035b4ae56268"
    end
    on_intel do
      url "https://github.com/eqty-dao/faucet/releases/download/v0.1.3/eqty-faucet-0.1.3-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "8d163c8f7fa836b3458e3b7f785f3d78febcb8c9e86ad05fa4a8e6e4fc40875d"
    end
  end

  def install
    bin.install "eqty-faucet"
    doc.install "LICENSE", "SOURCE.txt", "BUILD-INFO.json", "DEPENDENCIES.json", "third-party.md", "client.md"
    (share/"eqty-faucet/licenses").install Dir["licenses/*"]
  end

  test do
    assert_match "eqty-faucet 0.1.3", shell_output("#{bin}/eqty-faucet --version")
  end
end
