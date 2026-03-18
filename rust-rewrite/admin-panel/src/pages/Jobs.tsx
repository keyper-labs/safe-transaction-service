import IndexingStatus from '../components/jobs/IndexingStatus'
import ReindexForm from '../components/jobs/ReindexForm'
import ReprocessForm from '../components/jobs/ReprocessForm'
import OperationLog from '../components/jobs/OperationLog'

export default function Jobs() {
  return (
    <div>
      <h1 className="text-lg font-bold text-text mb-6">Jobs</h1>

      <div className="space-y-8">
        <IndexingStatus />

        <div className="border-t border-primary/10" />
        <ReindexForm />

        <div className="border-t border-primary/10" />
        <ReprocessForm />

        <div className="border-t border-primary/10" />
        <OperationLog />
      </div>
    </div>
  )
}
