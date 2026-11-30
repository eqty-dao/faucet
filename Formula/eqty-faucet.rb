class EqtyFaucet < Formula
  desc "Headless CPU proof-of-work client for the test-EQTY faucet"
  homepage "https://github.com/eqty-dao/faucet"
  version "0.1.1"
  license all_of: ["MIT", "LGPL-3.0-or-later"]
  on_macos do
    on_arm do
      url "https://github.com/eqty-dao/faucet/releases/download/v0.1.1/eqty-faucet-0.1.1-aarch64-apple-darwin.tar.gz"
      sha256 "0a922af6c0c182bddcf229873899f947aafe555119670338de232153c0bc6dd5"
    end
    on_intel do
      url "https://github.com/eqty-dao/faucet/releases/download/v0.1.1/eqty-faucet-0.1.1-x86_64-apple-darwin.tar.gz"
      sha256 "6853c8813ae1fe44e69eb0edadb6e0dce762335075f720a25285fa0d0b4295f0"
    end
  end
  on_linux do
    on_arm do
      url "https://github.com/eqty-dao/faucet/releases/download/v0.1.1/eqty-faucet-0.1.1-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "21f3e3784720cabe48f76823cc1ff9e9a1751007f926eaada359e8fcb850a093"
    end
    on_intel do
      url "https://github.com/eqty-dao/faucet/releases/download/v0.1.1/eqty-faucet-0.1.1-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "b849073eda7adc561291cd3e38223ad89a8c378eeec3c756c3ab02fe3f006205"
    end
  end

  def install
    bin.install "eqty-faucet"
    doc.install "LICENSE", "SOURCE.txt", "BUILD-INFO.json", "DEPENDENCIES.json", "third-party.md", "client.md"
    (share/"eqty-faucet/licenses").install Dir["licenses/*"]
  end

  test do
    assert_match "eqty-faucet 0.1.1", shell_output("#{bin}/eqty-faucet --version")
  end
end
