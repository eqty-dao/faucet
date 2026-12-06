class EqtyFaucet < Formula
  desc "Headless CPU proof-of-work client for the test-EQTY faucet"
  homepage "https://github.com/eqty-dao/faucet"
  version "0.3.0"
  license all_of: ["MIT", "LGPL-3.0-or-later"]
  on_macos do
    on_arm do
      url "https://github.com/eqty-dao/faucet/releases/download/v0.3.0/eqty-faucet-0.3.0-aarch64-apple-darwin.tar.gz"
      sha256 "1480fe5729bf71cc71a23c5b1306663dba0a62aedaf1c304f7f322df10530d93"
    end
    on_intel do
      url "https://github.com/eqty-dao/faucet/releases/download/v0.3.0/eqty-faucet-0.3.0-x86_64-apple-darwin.tar.gz"
      sha256 "c813b6ca20d4901c778414e69b8d39866fb36f9e490f8c52933686eabc64232f"
    end
  end
  on_linux do
    on_arm do
      url "https://github.com/eqty-dao/faucet/releases/download/v0.3.0/eqty-faucet-0.3.0-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "46c97360f46da5c2129504bffcc7e14f4a3cbacf1f3a4ca474f91ae5823c7321"
    end
    on_intel do
      url "https://github.com/eqty-dao/faucet/releases/download/v0.3.0/eqty-faucet-0.3.0-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "745ac1c20294fa1341b67785eb1cd1d0b0cd0954a6a63437e5b5bc831a04496f"
    end
  end

  def install
    bin.install "eqty-faucet"
    doc.install "LICENSE", "SOURCE.txt", "BUILD-INFO.json", "DEPENDENCIES.json", "third-party.md", "client.md"
    (share/"eqty-faucet/licenses").install Dir["licenses/*"]
  end

  test do
    assert_match "eqty-faucet 0.3.0", shell_output("#{bin}/eqty-faucet --version")
  end
end
