// SPDX-License-Identifier: MIT
pragma solidity 0.8.30;

// Local Anvil fixture only. Never deployed to a public chain.
contract Token {
    string public constant symbol = "EQTY";
    uint8 public constant decimals = 6;
    mapping(address => uint256) public balanceOf;
    bool public revertTransfers;
    bool public omitEvent;
    event Transfer(address indexed from, address indexed to, uint256 value);
    function fund(address account, uint256 amount) external { balanceOf[account] = amount; }
    function behavior(bool reverts, bool omit) external { revertTransfers = reverts; omitEvent = omit; }
    function transfer(address to, uint256 amount) external returns (bool) {
        require(!revertTransfers && balanceOf[msg.sender] >= amount);
        balanceOf[msg.sender] -= amount;
        balanceOf[to] += amount;
        if (!omitEvent) emit Transfer(msg.sender, to, amount);
        return true;
    }
}
contract Oracle {
    function getL1Fee(bytes memory) external pure returns (uint256) { return 0; }
    function getL1FeeUpperBound(uint256) external pure returns (uint256) { return 0; }
    function getOperatorFee(uint256) external pure returns (uint256) { return 0; }
}
