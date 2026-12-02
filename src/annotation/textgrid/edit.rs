use super::{Interval, Point, TextGrid, Tier};

#[derive(Debug, Clone, Copy)]
pub enum TimingEdit {
    Insert(f64),
    Move { index: usize, time: f64 },
    Remove(usize),
}

impl TextGrid {
    /// Interval indices denote the internal boundary after that interval.
    /// Point indices denote the point itself.
    pub fn edit_timing(
        &mut self,
        tier_index: usize,
        edit: TimingEdit,
    ) -> Result<Option<usize>, String> {
        let mut draft = self.clone();
        let tier = draft.tiers.get_mut(tier_index).ok_or("No tier selected")?;
        let selection = match tier {
            Tier::Interval { intervals, .. } => edit_intervals(intervals, edit)?,
            Tier::Point {
                points, xmin, xmax, ..
            } => edit_points(points, *xmin, *xmax, edit)?,
        };
        draft.validate().map_err(|error| error.to_string())?;
        *self = draft;
        Ok(selection)
    }
}

fn edit_intervals(
    intervals: &mut Vec<Interval>,
    edit: TimingEdit,
) -> Result<Option<usize>, &'static str> {
    match edit {
        TimingEdit::Insert(time) => {
            let index = intervals
                .iter()
                .position(|item| item.start < time && time < item.end)
                .ok_or("Choose a time strictly inside an interval")?;
            let previous_end = intervals[index].end;
            intervals[index].end = time;
            intervals.insert(
                index + 1,
                Interval {
                    start: time,
                    end: previous_end,
                    label: String::new(),
                },
            );
            Ok(Some(index))
        }
        TimingEdit::Move { index, time } => {
            let next = index
                .checked_add(1)
                .filter(|&i| i < intervals.len())
                .ok_or("No internal boundary selected")?;
            if !(intervals[index].start < time && time < intervals[next].end) {
                return Err("A boundary must remain between its two neighbors");
            }
            intervals[index].end = time;
            intervals[next].start = time;
            Ok(Some(index))
        }
        TimingEdit::Remove(index) => {
            let next = index
                .checked_add(1)
                .filter(|&i| i < intervals.len())
                .ok_or("No internal boundary selected")?;
            if !intervals[index].label.is_empty()
                && !intervals[next].label.is_empty()
                && intervals[index].label != intervals[next].label
            {
                return Err(
                    "The neighboring labels differ. Reconcile them before removing the boundary",
                );
            }
            let right = intervals.remove(next);
            intervals[index].end = right.end;
            if intervals[index].label.is_empty() {
                intervals[index].label = right.label;
            }
            Ok(None)
        }
    }
}

fn edit_points(
    points: &mut Vec<Point>,
    xmin: f64,
    xmax: f64,
    edit: TimingEdit,
) -> Result<Option<usize>, &'static str> {
    let (time, moving) = match edit {
        TimingEdit::Insert(time) => (time, None),
        TimingEdit::Move { index, time } if index < points.len() => (time, Some(index)),
        TimingEdit::Remove(index) if index < points.len() => {
            points.remove(index);
            return Ok(None);
        }
        _ => return Err("No point selected"),
    };
    if !time.is_finite() || time < xmin || time > xmax {
        return Err("A point must be within its tier's time range");
    }
    if points
        .iter()
        .enumerate()
        .any(|(index, point)| Some(index) != moving && point.time == time)
    {
        return Err("A point already exists at that time");
    }
    let label = moving
        .map(|index| points.remove(index).label)
        .unwrap_or_default();
    let index = points.partition_point(|point| point.time < time);
    points.insert(index, Point { time, label });
    Ok(Some(index))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grid() -> TextGrid {
        TextGrid {
            xmin: 0.0,
            xmax: 2.0,
            tiers: vec![
                Tier::Interval {
                    name: "words".into(),
                    xmin: 0.0,
                    xmax: 2.0,
                    intervals: vec![Interval {
                        start: 0.0,
                        end: 2.0,
                        label: "left".into(),
                    }],
                },
                Tier::Point {
                    name: "events".into(),
                    xmin: 0.0,
                    xmax: 2.0,
                    points: vec![
                        Point {
                            time: 0.2,
                            label: "onset".into(),
                        },
                        Point {
                            time: 1.3,
                            label: "peak".into(),
                        },
                    ],
                },
            ],
        }
    }

    #[test]
    fn split_move_and_remove_preserve_partition_and_label() {
        let mut edited = grid();
        assert_eq!(
            edited.edit_timing(0, TimingEdit::Insert(1.0)).unwrap(),
            Some(0)
        );
        assert_eq!(
            edited
                .edit_timing(
                    0,
                    TimingEdit::Move {
                        index: 0,
                        time: 0.7
                    }
                )
                .unwrap(),
            Some(0)
        );
        let Tier::Interval { intervals, .. } = &edited.tiers[0] else {
            panic!("wrong tier")
        };
        assert_eq!((intervals[0].end, intervals[1].start), (0.7, 0.7));
        assert_eq!(&intervals[0].label, "left");
        assert!(intervals[1].label.is_empty());
        assert!(edited
            .edit_timing(
                0,
                TimingEdit::Move {
                    index: 0,
                    time: f64::NAN
                }
            )
            .is_err());
        assert_eq!(edited.edit_timing(0, TimingEdit::Remove(0)).unwrap(), None);
        assert_eq!(edited, grid());
    }

    #[test]
    fn disallow_discarding_distinct_labels_and_protect_outer_boundaries() {
        let mut edited = grid();
        assert!(edited.edit_timing(0, TimingEdit::Insert(0.0)).is_err());
        assert!(edited.edit_timing(0, TimingEdit::Remove(0)).is_err());
        edited.edit_timing(0, TimingEdit::Insert(1.0)).unwrap();
        let Tier::Interval { intervals, .. } = &mut edited.tiers[0] else {
            panic!("wrong tier")
        };
        intervals[1].label = "right".into();
        let before = edited.clone();
        assert!(edited.edit_timing(0, TimingEdit::Remove(0)).is_err());
        assert!(edited
            .edit_timing(
                0,
                TimingEdit::Move {
                    index: 0,
                    time: 2.0
                }
            )
            .is_err());
        assert_eq!(edited, before);
    }

    #[test]
    fn point_movement_keeps_labels_sorted_and_exportable() {
        let mut edited = grid();
        assert_eq!(
            edited.edit_timing(1, TimingEdit::Insert(0.0)).unwrap(),
            Some(0)
        );
        assert_eq!(
            edited
                .edit_timing(
                    1,
                    TimingEdit::Move {
                        index: 1,
                        time: 2.0
                    }
                )
                .unwrap(),
            Some(2)
        );
        let Tier::Point { points, .. } = &edited.tiers[1] else {
            panic!("wrong tier")
        };
        assert_eq!((&*points[2].label, points[2].time), ("onset", 2.0));
        let before = edited.clone();
        assert!(edited
            .edit_timing(
                1,
                TimingEdit::Move {
                    index: 2,
                    time: 1.3
                }
            )
            .is_err());
        assert!(edited.edit_timing(1, TimingEdit::Insert(-0.1)).is_err());
        assert_eq!(edited, before);
        edited.edit_timing(1, TimingEdit::Remove(1)).unwrap();
        let encoded = edited.to_praat_long().unwrap();
        assert_eq!(TextGrid::parse(&encoded).unwrap(), edited);
    }
}
