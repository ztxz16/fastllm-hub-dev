// Return the peak total memory (GiB) of active GPU jobs.
// A job occupies [start, end). All times are integer ticks.
export function peakGiB(jobs) {
  const events = []
  for (const {start, end, gib} of jobs) {
    events.push({time: start, delta: gib}, {time: end, delta: -gib})
  }
  events.sort((a, b) => a.time - b.time)
  let used = 0, peak = 0
  for (const event of events) {
    used += event.delta
    peak = Math.max(peak, used)
  }
  return peak
}
