export function ActivityIndicator({label}:{label:string}) {
  return <div className="run-activity" role="status">
    <span className="run-activity-dots" aria-hidden="true"><span/><span/><span/></span>
    <span>{label}</span>
  </div>;
}
