import { useMemo, useState } from 'react';
import { CalendarDays, ChevronDown, ChevronRight, History } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import SourceRow from './SourceRow';

interface SourceTimelineMonth {
  id: string;
  month: string;
  count: number;
}

export default function SourceTimeline({
  label,
  months,
  onExpand,
  selectedAlbumId,
  onSelectAlbum,
  showCounts,
}: {
  label: string;
  months: SourceTimelineMonth[];
  onExpand(): void;
  selectedAlbumId: string | null;
  onSelectAlbum(albumId: string, albumName: string, images: string[]): void;
  showCounts: boolean;
}) {
  const { i18n } = useTranslation();
  const [isOpen, setOpen] = useState(false);
  const [openYear, setOpenYear] = useState<string | null>(null);

  const years = useMemo(() => {
    const byYear = new Map<string, { month: string; count: number; id: string }[]>();
    for (const bucket of months) {
      const year = bucket.month.slice(0, 4);
      byYear.set(year, [...(byYear.get(year) ?? []), { month: bucket.month, count: bucket.count, id: bucket.id }]);
    }
    return [...byYear.entries()];
  }, [months]);

  const monthName = (month: string) => {
    const [year, monthIndex] = month.split('-').map(Number);
    return new Date(year, monthIndex - 1, 1).toLocaleDateString(i18n.language, { month: 'long', year: 'numeric' });
  };

  const toggle = () => {
    if (!isOpen) onExpand();
    setOpen(!isOpen);
  };

  return (
    <>
      <SourceRow
        rowKey="timeline"
        icon={History}
        label={label}
        isSelected={false}
        onSelect={toggle}
        trailing={isOpen ? <ChevronDown size={14} /> : <ChevronRight size={14} />}
      />
      {isOpen &&
        years.map(([year, buckets]) => (
          <div key={year} className="pl-4">
            <SourceRow
              rowKey={`timeline-year-${year}`}
              icon={CalendarDays}
              label={year}
              count={buckets.reduce((sum, b) => sum + b.count, 0)}
              showCount={showCounts}
              isSelected={false}
              onSelect={() => setOpenYear(openYear === year ? null : year)}
            />
            {openYear === year &&
              buckets.map(({ month, count, id }) => (
                <div key={month} className="pl-4">
                  <SourceRow
                    rowKey={`timeline-month-${month}`}
                    icon={CalendarDays}
                    label={monthName(month)}
                    count={count}
                    showCount={showCounts}
                    isSelected={selectedAlbumId === id}
                    onSelect={() => onSelectAlbum(id, monthName(month), [])}
                  />
                </div>
              ))}
          </div>
        ))}
    </>
  );
}
