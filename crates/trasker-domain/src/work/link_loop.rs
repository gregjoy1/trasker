use std::collections::{BTreeMap, VecDeque};

use thiserror::Error;

use crate::TaskId;

/// A link would close a loop, so work would wait for itself (R5).
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("the link would make a loop")]
pub struct LinkLoop {
    /// The tasks of the loop, in the direction of the links. The caller cannot
    /// always read all of them.
    pub tasks: Vec<TaskId>,
}

/// Refuses a link that would close a loop. `links` has each link of the same
/// type on a path that starts at `target`, as its source and its target.
pub(super) fn refuse(
    source: TaskId,
    target: TaskId,
    links: &[(TaskId, TaskId)],
) -> Result<(), LinkLoop> {
    let mut next = BTreeMap::<_, Vec<_>>::new();

    for (from, to) in links {
        next.entry(*from).or_default().push(*to);
    }

    // It searches from the end of the new link, so that each task knows the one
    // before it. The first path is a shortest one.
    let mut before = BTreeMap::from([(target, source)]);
    let mut waiting = VecDeque::from([target]);

    while let Some(task) = waiting.pop_front() {
        if task == source {
            return Err(LinkLoop {
                tasks: path(source, target, &before),
            });
        }

        for to in next.get(&task).into_iter().flatten() {
            before.entry(*to).or_insert_with(|| {
                waiting.push_back(*to);

                task
            });
        }
    }

    Ok(())
}

/// The path from the source, over the new link, to the last task before the
/// source again.
fn path(source: TaskId, target: TaskId, before: &BTreeMap<TaskId, TaskId>) -> Vec<TaskId> {
    let mut tasks = Vec::new();
    let mut task = source;

    while let Some(previous) = before.get(&task) {
        tasks.push(*previous);

        if task == target {
            break;
        }

        task = *previous;
    }

    tasks.reverse();

    tasks
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    fn task(id: u128) -> TaskId {
        TaskId::new(Uuid::from_u128(id))
    }

    fn check(source: u128, target: u128, links: &[(u128, u128)]) -> Option<Vec<u128>> {
        let links: Vec<_> = links
            .iter()
            .map(|(from, to)| (task(*from), task(*to)))
            .collect();

        refuse(task(source), task(target), &links)
            .err()
            .map(|found| {
                found
                    .tasks
                    .iter()
                    .map(|id| id.as_uuid().as_u128())
                    .collect()
            })
    }

    #[test]
    fn a_link_without_a_way_back_is_permitted() {
        assert_eq!(check(1, 2, &[]), None);
        assert_eq!(check(1, 2, &[(2, 3), (3, 4), (2, 4)]), None);
        // An old loop does not stop the search.
        assert_eq!(check(1, 2, &[(2, 3), (3, 2)]), None);
    }

    #[test]
    fn a_loop_names_the_tasks_of_the_shortest_way_back() {
        assert_eq!(check(1, 1, &[]), Some(vec![1]));
        assert_eq!(check(1, 2, &[(2, 1)]), Some(vec![1, 2]));
        assert_eq!(
            check(1, 2, &[(2, 3), (3, 4), (4, 1), (2, 5), (5, 1), (5, 6)]),
            Some(vec![1, 2, 5])
        );
    }
}
