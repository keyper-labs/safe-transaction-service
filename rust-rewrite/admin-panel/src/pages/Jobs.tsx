import { useSearchParams } from 'react-router-dom'
import IndexingStatus from '../components/jobs/IndexingStatus'
import ReindexForm from '../components/jobs/ReindexForm'
import ReprocessForm from '../components/jobs/ReprocessForm'
import CliToolsSection from '../components/jobs/CliToolsSection'
import OperationLog from '../components/jobs/OperationLog'

export default function Jobs() {
  const [searchParams] = useSearchParams()
  const reindex = searchParams.get('reindex') ?? undefined
  const fromBlock = searchParams.get('fromBlock')

  return (
    <div>
      <h1 className="text-lg font-bold text-text mb-6">Jobs</h1>

      <div className="space-y-8">
        <IndexingStatus />

        <div className="border-t border-primary/10" />
        <ReindexForm
          highlightType={reindex}
          initialBlock={fromBlock ? parseInt(fromBlock, 10) : undefined}
        />

        <div className="border-t border-primary/10" />
        <ReprocessForm />

        <div className="border-t border-primary/10" />
        <CliToolsSection />

        <div className="border-t border-primary/10" />
        <OperationLog />
      </div>
    </div>
  )
}
