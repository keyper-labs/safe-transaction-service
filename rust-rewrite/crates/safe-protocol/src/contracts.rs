use alloy_sol_types::sol;

sol! {
    interface IGnosisSafe {
        function getOwners() external view returns (address[] memory);
        function getThreshold() external view returns (uint256);
        function nonce() external view returns (uint256);
        function VERSION() external view returns (string memory);
        function getModulesPaginated(address start, uint256 pageSize)
            external view returns (address[] memory array, address next);
        function approvedHashes(address owner, bytes32 hash)
            external view returns (uint256);
        function isOwner(address owner) external view returns (bool);
        function domainSeparator() external view returns (bytes32);

        event ExecutionSuccess(bytes32 indexed txHash, uint256 payment);
        event ExecutionFailure(bytes32 indexed txHash, uint256 payment);
        event AddedOwner(address indexed owner);
        event RemovedOwner(address indexed owner);
        event ChangedThreshold(uint256 threshold);
        event EnabledModule(address indexed module);
        event DisabledModule(address indexed module);
        event ChangedGuard(address indexed guard);
        event ChangedFallbackHandler(address indexed handler);
        event SafeSetup(
            address indexed initiator,
            address[] owners,
            uint256 threshold,
            address initializer,
            address fallbackHandler
        );
        event ApproveHash(bytes32 indexed approvedHash, address indexed owner);
        event SignMsg(bytes32 indexed msgHash);
        event ExecutionFromModuleSuccess(address indexed module);
        event ExecutionFromModuleFailure(address indexed module);
        event SafeMultiSigTransaction(
            address to,
            uint256 value,
            bytes data,
            uint8 operation,
            uint256 safeTxGas,
            uint256 baseGas,
            uint256 gasPrice,
            address gasToken,
            address refundReceiver,
            bytes signatures,
            bytes additionalInfo
        );
        event SafeModuleTransaction(
            address module,
            address to,
            uint256 value,
            bytes data,
            uint8 operation
        );
    }

    interface IGnosisSafeProxyFactory {
        event ProxyCreation(address indexed proxy, address singleton);
    }
}
