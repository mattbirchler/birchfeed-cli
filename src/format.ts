// The row's age column, ported from the web client's compactTime: how long ago
// the publisher says the article was written.
export function compactTime(date: Date | null, now: Date): string {
  if (!date) return '';
  const mins = Math.floor((now.getTime() - date.getTime()) / 60_000);
  if (mins < 1) return 'now';
  if (mins < 60) return `${mins}m`;
  const hours = Math.floor(mins / 60);
  if (hours < 24) return `${hours}h`;
  const days = Math.floor(hours / 24);
  if (days < 7) return `${days}d`;
  // Older than a week: a date is more useful than a growing day count. Same
  // calendar year drops the year, matching how you'd say it out loud.
  const sameYear = date.getFullYear() === now.getFullYear();
  return date.toLocaleDateString('en-US', sameYear
    ? { month: 'short', day: 'numeric' }
    : { month: 'short', day: 'numeric', year: 'numeric' });
}
