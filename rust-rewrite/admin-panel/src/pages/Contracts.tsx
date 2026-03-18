import { useState } from 'react'
import ContractTable from '../components/contracts/ContractTable'
import ContractDialog from '../components/contracts/ContractDialog'
import AbiTable from '../components/contracts/AbiTable'
import AbiDialog from '../components/contracts/AbiDialog'
import type { Contract, ContractAbi } from '../api/contracts'

type Tab = 'contracts' | 'abis'

export default function Contracts() {
  const [tab, setTab] = useState<Tab>('contracts')

  const [contractDialogOpen, setContractDialogOpen] = useState(false)
  const [editingContract, setEditingContract] = useState<Contract | null>(null)

  const [abiDialogOpen, setAbiDialogOpen] = useState(false)
  const [editingAbi, setEditingAbi] = useState<ContractAbi | null>(null)

  function handleAddContract() {
    setEditingContract(null)
    setContractDialogOpen(true)
  }

  function handleEditContract(contract: Contract) {
    setEditingContract(contract)
    setContractDialogOpen(true)
  }

  function handleAddAbi() {
    setEditingAbi(null)
    setAbiDialogOpen(true)
  }

  function handleEditAbi(abi: ContractAbi) {
    setEditingAbi(abi)
    setAbiDialogOpen(true)
  }

  return (
    <div>
      <div className="flex items-center justify-between mb-6">
        <h1 className="text-lg font-bold text-white">Contracts</h1>
        <button
          type="button"
          onClick={tab === 'contracts' ? handleAddContract : handleAddAbi}
          className="bg-primary text-black rounded-lg px-4 py-2 text-sm font-semibold transition-colors hover:bg-primary/90"
        >
          {tab === 'contracts' ? '+ Add Contract' : '+ Add ABI'}
        </button>
      </div>

      <div className="flex gap-1 mb-6">
        <button
          type="button"
          onClick={() => setTab('contracts')}
          className={`px-4 py-2 text-sm rounded-lg transition-colors ${
            tab === 'contracts'
              ? 'bg-primary/10 text-primary font-medium'
              : 'text-text-secondary hover:text-text'
          }`}
        >
          Contracts
        </button>
        <button
          type="button"
          onClick={() => setTab('abis')}
          className={`px-4 py-2 text-sm rounded-lg transition-colors ${
            tab === 'abis'
              ? 'bg-primary/10 text-primary font-medium'
              : 'text-text-secondary hover:text-text'
          }`}
        >
          ABIs
        </button>
      </div>

      {tab === 'contracts' ? (
        <ContractTable onEdit={handleEditContract} onAdd={handleAddContract} />
      ) : (
        <AbiTable onEdit={handleEditAbi} onAdd={handleAddAbi} />
      )}

      <ContractDialog
        open={contractDialogOpen}
        contract={editingContract}
        onClose={() => setContractDialogOpen(false)}
        onSuccess={() => {}}
      />

      <AbiDialog
        open={abiDialogOpen}
        abi={editingAbi}
        onClose={() => setAbiDialogOpen(false)}
        onSuccess={() => {}}
      />
    </div>
  )
}
