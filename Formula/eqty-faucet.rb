class EqtyFaucet < Formula
  desc "Headless CPU proof-of-work client for the test-EQTY faucet"
  homepage "https://github.com/eqty-dao/faucet"
  version "0.2.0"
  license all_of: ["MIT", "LGPL-3.0-or-later"]
  on_macos do
    on_arm do
      url "https://github.com/eqty-dao/faucet/releases/download/v0.2.0/eqty-faucet-0.2.0-aarch64-apple-darwin.tar.gz"
      sha256 "a4772a5c2287508b6a0681b5b1c7fa4fc0197543435a34ce017ecc935fcd5c3c"
    end
    on_intel do
      url "https://github.com/eqty-dao/faucet/releases/download/v0.2.0/eqty-faucet-0.2.0-x86_64-apple-darwin.tar.gz"
      sha256 "218281b75cf6ca2975bedbc24394e3f7fb616007a607d24b0d3142d6523738a0"
    end
  end
  on_linux do
    on_arm do
      url "https://github.com/eqty-dao/faucet/releases/download/v0.2.0/eqty-faucet-0.2.0-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "25eea5263b289d254fdcf1f1d8f928e9ec185e8b2c07e1e392687674f4662bdb"
    end
    on_intel do
      url "https://github.com/eqty-dao/faucet/releases/download/v0.2.0/eqty-faucet-0.2.0-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "a34c15e4e18ded3469d7afdbfc31daa776f65950b81b4b751cddb929cc4f99c1"
    end
  end

  def install
    bin.install "eqty-faucet"
    doc.install "LICENSE", "SOURCE.txt", "BUILD-INFO.json", "DEPENDENCIES.json", "third-party.md", "client.md"
    (share/"eqty-faucet/licenses").install Dir["licenses/*"]
  end

  test do
    assert_match "eqty-faucet 0.2.0", shell_output("#{bin}/eqty-faucet --version")
  end
end
