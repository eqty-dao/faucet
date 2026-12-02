class EqtyFaucet < Formula
  desc "Headless CPU proof-of-work client for the test-EQTY faucet"
  homepage "https://github.com/eqty-dao/faucet"
  version "0.1.6"
  license all_of: ["MIT", "LGPL-3.0-or-later"]
  on_macos do
    on_arm do
      url "https://github.com/eqty-dao/faucet/releases/download/v0.1.6/eqty-faucet-0.1.6-aarch64-apple-darwin.tar.gz"
      sha256 "03483f84a924f0a44dbcc6ea48078853e03711395118292fa90c5d01eda426a6"
    end
    on_intel do
      url "https://github.com/eqty-dao/faucet/releases/download/v0.1.6/eqty-faucet-0.1.6-x86_64-apple-darwin.tar.gz"
      sha256 "9d5bb6cf35f7f82b7551abd9e3d8b49d999c3afc13a16160c73859613976499b"
    end
  end
  on_linux do
    on_arm do
      url "https://github.com/eqty-dao/faucet/releases/download/v0.1.6/eqty-faucet-0.1.6-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "824e495f096778846c7cc424da24f29d511bff9c20dd9085209f4b1b86046f30"
    end
    on_intel do
      url "https://github.com/eqty-dao/faucet/releases/download/v0.1.6/eqty-faucet-0.1.6-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "e5345c327a0870faf15a1190cc4e0c1e472023a292fb07123cd3e7a199ee661c"
    end
  end

  def install
    bin.install "eqty-faucet"
    doc.install "LICENSE", "SOURCE.txt", "BUILD-INFO.json", "DEPENDENCIES.json", "third-party.md", "client.md"
    (share/"eqty-faucet/licenses").install Dir["licenses/*"]
  end

  test do
    assert_match "eqty-faucet 0.1.6", shell_output("#{bin}/eqty-faucet --version")
  end
end
