use super::Priority;
use crate::{TaskId, Timestamp};

/// The value that decides the order of a task list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TaskSort {
    /// The highest priority is first.
    #[default]
    Priority,
    /// The oldest task is first.
    CreatedAt,
    /// The last changed task is first.
    UpdatedAt,
    /// The earliest date is first. Tasks without a date are always last.
    DueAt,
}

/// The order of a task list. The usual one is by priority. `next` uses it too.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TaskOrder {
    /// The value that decides first.
    pub sort: TaskSort,
    /// Reverses only this value. Of two equal tasks, the older one is still
    /// first.
    pub is_reversed: bool,
}

/// The values of a task that can decide its place.
#[derive(Clone, Copy, Debug)]
#[expect(missing_docs, reason = "the methods of `Task` describe the values")]
pub struct SortValues {
    pub priority: Priority,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
    pub due_at: Option<Timestamp>,
    pub id: TaskId,
}

/// The place of a task in one order. Only places of the same order can be
/// compared, and the lowest one is first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct TaskPlace {
    // The derived order compares the fields from the first to the last.
    /// The value of the order, changed so that the lowest number is first.
    pub rank: i64,
    /// The older one of two tasks with the same rank is first.
    pub created_at: Timestamp,
    /// Decides between tasks of the same age.
    pub id: TaskId,
}

impl TaskOrder {
    /// The place of a task with these values.
    #[must_use]
    pub fn place(self, values: SortValues) -> TaskPlace {
        let SortValues {
            priority,
            created_at,
            updated_at,
            due_at,
            id,
        } = values;
        let rank = match self.sort {
            TaskSort::Priority => Some(rank_of(priority)),
            TaskSort::CreatedAt => Some(created_at.unix_millis()),
            TaskSort::UpdatedAt => Some(-updated_at.unix_millis()),
            TaskSort::DueAt => due_at.map(Timestamp::unix_millis),
        };

        TaskPlace {
            rank: rank.map_or(i64::MAX, |rank| if self.is_reversed { -rank } else { rank }),
            created_at,
            id,
        }
    }
}

/// The highest priority is first, so it has the lowest number.
fn rank_of(priority: Priority) -> i64 {
    match priority {
        Priority::Urgent => 1,
        Priority::High => 2,
        Priority::Medium => 3,
        Priority::Low => 4,
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    /// The numbers of the tasks in an order.
    fn sorted(sort: TaskSort, is_reversed: bool) -> Vec<u128> {
        use Priority::{High, Low, Urgent};

        // The number, the priority, and when it was created, changed and is due.
        let tasks = [
            (1, Low, 10, 40, None),
            (2, Urgent, 20, 20, Some(200)),
            (3, High, 30, 50, Some(100)),
            (4, High, 20, 50, Some(200)),
            (5, High, 20, 50, None),
        ];
        let order = TaskOrder { sort, is_reversed };
        let mut places = tasks.map(|(id, priority, created_at, updated_at, due_at)| {
            order.place(SortValues {
                priority,
                created_at: Timestamp::from_unix_millis(created_at),
                updated_at: Timestamp::from_unix_millis(updated_at),
                due_at: due_at.map(Timestamp::from_unix_millis),
                id: TaskId::new(Uuid::from_u128(id)),
            })
        });

        places.sort();
        places.map(|place| place.id.as_uuid().as_u128()).to_vec()
    }

    #[test]
    fn each_order_has_its_first_task_and_equal_tasks_start_with_the_oldest() {
        assert_eq!(sorted(TaskSort::Priority, false), [2, 4, 5, 3, 1]);
        assert_eq!(sorted(TaskSort::CreatedAt, false), [1, 2, 4, 5, 3]);
        assert_eq!(sorted(TaskSort::UpdatedAt, false), [4, 5, 3, 1, 2]);
        assert_eq!(sorted(TaskSort::DueAt, false), [3, 2, 4, 1, 5]);
    }

    #[test]
    fn a_reversed_order_keeps_equal_tasks_by_age_and_tasks_without_a_date_last() {
        assert_eq!(sorted(TaskSort::Priority, true), [1, 4, 5, 3, 2]);
        assert_eq!(sorted(TaskSort::CreatedAt, true), [3, 2, 4, 5, 1]);
        assert_eq!(sorted(TaskSort::UpdatedAt, true), [2, 1, 4, 5, 3]);
        assert_eq!(sorted(TaskSort::DueAt, true), [2, 4, 3, 1, 5]);
    }
}
