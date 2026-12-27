use std::collections::{BTreeMap, BTreeSet};

use thiserror::Error;

use super::{Blockers, LinkLoop, Task, link_loop};
use crate::{
    Changed, LaneId, RelationId, TaskId, Timestamp,
    events::{EventData, RelationChanged, TaskOfLane},
};

/// What a relation says about its two tasks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RelationType {
    /// The target cannot sensibly start before the source closes.
    Blocks,
    /// The source is the same work as the target.
    Duplicates,
    /// The tasks are connected. The direction has no meaning.
    RelatesTo,
    /// The source was created because of the target.
    SpawnedFrom,
    /// The text of the source names the target. Only the tracker adds and
    /// removes this type: `Relation::add_mentions` and `Relation::remove_mentions`.
    Mentions,
}

/// A typed link between two tasks. It never changes: an actor can only add or
/// remove it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Relation(StoredRelation);

/// The values of a relation, for code that loads one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(missing_docs, reason = "the methods of `Relation` describe the values")]
pub struct StoredRelation {
    pub id: RelationId,
    pub relation_type: RelationType,
    pub source: TaskId,
    pub target: TaskId,
    pub created_at: Timestamp,
}

/// The values of a relation that does not exist yet.
#[derive(Clone, Copy, Debug)]
#[expect(missing_docs, reason = "the methods of `Relation` describe the values")]
pub struct NewRelation<'a> {
    pub id: RelationId,
    pub relation_type: RelationType,
    pub source: &'a Task,
    pub target: &'a Task,
    pub created_at: Timestamp,
}

/// The facts for new relations. After each new relation they contain it, so one
/// command can add many.
#[derive(Clone, Debug, Default)]
pub struct RelationFacts {
    /// The relations of the source with the target. Others have no effect.
    pub relations: Vec<Relation>,
    /// Each `blocks` relation on a path that starts at the target, as its source
    /// and its target. Only a new `blocks` relation needs them.
    pub blocks: Vec<(TaskId, TaskId)>,
    /// The blockers of the target. Only a new `blocks` relation needs them.
    pub blockers: Blockers,
}

/// The reason that two tasks do not get a relation.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum AddRelationError {
    /// Both sides are the same task.
    #[error("a task cannot have a relation to itself")]
    ToItself,
    /// The pair has a relation of this type in the other direction. For `blocks`,
    /// this is a loop.
    #[error("the tasks have this relation in the other direction")]
    Reversed,
    /// A task would block itself through other tasks.
    #[error(transparent)]
    Loop(#[from] LinkLoop),
}

impl Relation {
    /// Links two tasks. If they have this relation, nothing changes.
    ///
    /// # Errors
    ///
    /// Refuses a relation of a task to itself, a second one of the same type
    /// between two tasks, and a loop of `blocks` relations.
    pub fn add(
        new: NewRelation<'_>,
        facts: &mut RelationFacts,
    ) -> Result<Changed<Self>, AddRelationError> {
        let NewRelation {
            id,
            relation_type,
            source,
            target,
            created_at,
        } = new;
        let relation = Self(StoredRelation {
            id,
            relation_type,
            source: source.id(),
            target: target.id(),
            created_at,
        });

        if source.id() == target.id() {
            return Err(AddRelationError::ToItself);
        }

        let (source_id, target_id) = (source.id(), target.id());
        let has = |source, target| {
            let mut relations = facts.relations.iter().copied();

            relations.find(|other| other.is(relation_type, source, target))
        };

        if let Some(existing) = has(source_id, target_id) {
            return Ok(Changed::existing(existing, []));
        }

        if relation_type == RelationType::Blocks {
            // The other direction is the shortest loop.
            link_loop::refuse(source_id, target_id, &facts.blocks)?;
            facts.blocks.push((source_id, target_id));
        } else if relation_type != RelationType::Mentions && has(target_id, source_id).is_some() {
            return Err(AddRelationError::Reversed);
        }

        facts.relations.push(relation);

        let event = EventData::RelationAdded(RelationChanged {
            relation,
            lanes: lanes(source, target),
        });

        Ok(
            Changed::new(relation, event).calculate(|_| match relation_type {
                RelationType::Blocks => facts.blockers.add(source, target),
                RelationType::Duplicates
                | RelationType::RelatesTo
                | RelationType::SpawnedFrom
                | RelationType::Mentions => None,
            }),
        )
    }

    /// Ends the relation between its two tasks. `blockers` has the blockers of
    /// the target.
    #[must_use]
    pub fn remove(self, source: &Task, target: &Task, blockers: &mut Blockers) -> Changed<Self> {
        let event = EventData::RelationRemoved(RelationChanged {
            relation: self,
            lanes: lanes(source, target),
        });

        Changed::existing(self, [event]).calculate(|_| match self.0.relation_type {
            RelationType::Blocks => blockers.remove(source.id(), target.id()),
            RelationType::Duplicates
            | RelationType::RelatesTo
            | RelationType::SpawnedFrom
            | RelationType::Mentions => None,
        })
    }

    /// Adds the `mentions` relations that a new text of a task makes.
    ///
    /// `mentioned` has the tasks that this text names, and `current` has the
    /// relations of this type that start at the task. `new_id` gives the
    /// identifier of a new relation.
    #[must_use]
    pub fn add_mentions(
        source: &Task,
        mentioned: &[TaskOfLane],
        current: &[(Self, LaneId)],
        mut new_id: impl FnMut() -> RelationId,
        now: Timestamp,
    ) -> Vec<Changed<Self>> {
        // Two keys can name one task, because an old key stays correct.
        let mut to_add: BTreeMap<_, _> = mentioned
            .iter()
            .map(|target| (target.task, target.lane))
            .collect();

        to_add.remove(&source.id());

        for (relation, _) in current {
            to_add.remove(&relation.target());
        }

        to_add
            .into_iter()
            .map(|(target, lane)| {
                let relation = Self(StoredRelation {
                    id: new_id(),
                    relation_type: RelationType::Mentions,
                    source: source.id(),
                    target,
                    created_at: now,
                });
                let event = EventData::RelationAdded(RelationChanged {
                    relation,
                    lanes: [source.lane(), lane],
                });

                Changed::new(relation, event)
            })
            .collect()
    }

    /// Removes the `mentions` relations of a task that lost their last mention.
    ///
    /// `mentioned` has the tasks that all texts of the task together name, and
    /// `current` has its relations of this type, each with the lane of its
    /// target.
    #[must_use]
    pub fn remove_mentions(
        source: &Task,
        mentioned: &[TaskOfLane],
        current: &[(Self, LaneId)],
    ) -> Vec<Changed<Self>> {
        let mentioned: BTreeSet<_> = mentioned.iter().map(|target| target.task).collect();

        current
            .iter()
            .filter(|(relation, _)| !mentioned.contains(&relation.target()))
            .map(|(relation, lane)| {
                let event = EventData::RelationRemoved(RelationChanged {
                    relation: *relation,
                    lanes: [source.lane(), *lane],
                });

                Changed::existing(*relation, [event])
            })
            .collect()
    }

    /// Builds a relation that a store already contains.
    #[must_use]
    pub fn from_stored(stored: StoredRelation) -> Self {
        Self(stored)
    }

    /// Says if this relation is the one that a caller names with its type and
    /// its two tasks.
    #[must_use]
    pub fn is(&self, relation_type: RelationType, source: TaskId, target: TaskId) -> bool {
        let sides = (self.0.source, self.0.target);

        self.0.relation_type == relation_type
            && (sides == (source, target)
                || (relation_type == RelationType::RelatesTo && sides == (target, source)))
    }

    /// The permanent identifier.
    #[must_use]
    pub fn id(&self) -> RelationId {
        self.0.id
    }

    /// What the relation says.
    #[must_use]
    pub fn relation_type(&self) -> RelationType {
        self.0.relation_type
    }

    /// The task that the relation starts at.
    #[must_use]
    pub fn source(&self) -> TaskId {
        self.0.source
    }

    /// The task that the relation points to.
    #[must_use]
    pub fn target(&self) -> TaskId {
        self.0.target
    }

    /// When an actor added the relation.
    #[must_use]
    pub fn created_at(&self) -> Timestamp {
        self.0.created_at
    }
}

fn lanes(source: &Task, target: &Task) -> [LaneId; 2] {
    [source.lane(), target.lane()]
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use uuid::Uuid;

    use super::*;
    use crate::{
        ActorId, StatusId,
        access::Origin,
        flow::StatusType,
        work::{Metadata, Priority, StoredTask, TaskKey, Title},
    };

    const NOW: Timestamp = Timestamp::from_unix_millis(9);

    /// A task in a lane of its own.
    fn task(id: u128, status_type: StatusType) -> Task {
        Task::from_stored(StoredTask {
            id: TaskId::new(Uuid::from_u128(id)),
            key: TaskKey::parse(&format!("ENG-{id}")).unwrap(),
            title: Title::new("Fix login").unwrap(),
            description: None,
            lane: LaneId::new(Uuid::from_u128(100 + id)),
            status: StatusId::new(Uuid::from_u128(200)),
            status_type,
            parent: None,
            project: None,
            priority: Priority::Medium,
            due_at: None,
            assignment: None,
            labels: BTreeSet::new(),
            origin: Origin::Internal,
            external_ref: None,
            metadata: Metadata::default(),
            created_by: ActorId::new(Uuid::from_u128(201)),
            created_at: NOW,
            updated_at: NOW,
        })
    }

    fn open(id: u128) -> Task {
        task(id, StatusType::Todo)
    }

    fn add(
        facts: &mut RelationFacts,
        relation_type: RelationType,
        source: &Task,
        target: &Task,
    ) -> Result<Changed<Relation>, AddRelationError> {
        let new = NewRelation {
            id: RelationId::new(Uuid::from_u128(300)),
            relation_type,
            source,
            target,
            created_at: NOW,
        };

        Relation::add(new, facts)
    }

    fn effects<T>(changed: &Changed<T>) -> Vec<EventData> {
        changed
            .events_with_effects()
            .flat_map(|(_, effects)| effects)
            .cloned()
            .collect()
    }

    #[test]
    fn a_pair_has_one_relation_of_each_type() {
        use RelationType::{Blocks, Duplicates, Mentions, RelatesTo, SpawnedFrom};

        let (one, two) = (open(1), open(2));
        let mut facts = RelationFacts::default();

        for relation_type in [Blocks, Duplicates, RelatesTo, SpawnedFrom, Mentions] {
            let first = add(&mut facts, relation_type, &one, &two).unwrap();
            let again = add(&mut facts, relation_type, &one, &two).unwrap();
            let reversed = add(&mut facts, relation_type, &two, &one);

            assert_eq!((first.is_new(), first.events().len()), (true, 1));
            assert_eq!((again.is_new(), again.events().len()), (false, 0));
            assert_eq!(again.object(), first.object());

            let expected = match relation_type {
                // Only this type has no direction.
                RelatesTo => Ok(again),
                Blocks => Err(LinkLoop {
                    tasks: vec![two.id(), one.id()],
                }
                .into()),
                Duplicates | SpawnedFrom => Err(AddRelationError::Reversed),
                // Each text can name the other task.
                Mentions => {
                    assert!(reversed.unwrap().is_new());

                    continue;
                }
            };

            assert_eq!(reversed, expected);
        }
    }

    #[test]
    fn the_mentions_follow_the_text() {
        let [source, kept, gone, new] = [1, 2, 3, 4].map(open);
        let mention = |target: &Task, id| {
            Relation::from_stored(StoredRelation {
                id: RelationId::new(Uuid::from_u128(id)),
                relation_type: RelationType::Mentions,
                source: source.id(),
                target: target.id(),
                created_at: NOW,
            })
        };
        let change_of = |relation, target: &Task| RelationChanged {
            relation,
            lanes: [source.lane(), target.lane()],
        };
        let current = [
            (mention(&kept, 300), kept.lane()),
            (mention(&gone, 301), gone.lane()),
        ];
        // The text names one task with its old and its new key.
        let mentioned = [&source, &new, &kept, &new].map(TaskOfLane::of);
        let removed = Relation::remove_mentions(&source, &mentioned, &current);
        let added = Relation::add_mentions(
            &source,
            &mentioned,
            &current,
            || RelationId::new(Uuid::from_u128(302)),
            NOW,
        );
        let events = |changes: &[Changed<Relation>]| -> Vec<_> {
            changes.iter().flat_map(Changed::events).cloned().collect()
        };

        assert_eq!(
            events(&removed),
            [EventData::RelationRemoved(change_of(
                mention(&gone, 301),
                &gone
            ))]
        );
        assert_eq!(
            events(&added),
            [EventData::RelationAdded(change_of(
                mention(&new, 302),
                &new
            ))]
        );
    }

    #[test]
    fn a_task_has_no_relation_to_itself() {
        let one = open(1);

        for relation_type in [RelationType::Blocks, RelationType::RelatesTo] {
            assert_eq!(
                add(&mut RelationFacts::default(), relation_type, &one, &one),
                Err(AddRelationError::ToItself)
            );
        }
    }

    #[test]
    fn only_blocks_cannot_make_a_loop() {
        let [one, two, three] = [1, 2, 3].map(open);

        for (relation_type, is_loop) in [
            (RelationType::Blocks, true),
            (RelationType::SpawnedFrom, false),
        ] {
            let mut facts = RelationFacts::default();

            add(&mut facts, relation_type, &one, &two).unwrap();
            add(&mut facts, relation_type, &two, &three).unwrap();

            let last = add(&mut facts, relation_type, &three, &one);

            if is_loop {
                let tasks = vec![three.id(), one.id(), two.id()];

                assert_eq!(last, Err(LinkLoop { tasks }.into()));
            } else {
                assert!(last.is_ok());
            }
        }
    }

    #[test]
    fn only_the_first_open_blocker_and_the_end_of_the_last_one_give_an_event() {
        let closed = task(1, StatusType::Done);
        let [first, second, blocked] = [2, 3, 4].map(open);
        let mut facts = RelationFacts::default();
        let mut relations = Vec::new();

        for (blocker, expected) in [
            (&closed, vec![]),
            (
                &first,
                vec![EventData::TaskBlocked(TaskOfLane::of(&blocked))],
            ),
            (&second, vec![]),
        ] {
            let added = add(&mut facts, RelationType::Blocks, blocker, &blocked).unwrap();

            assert_eq!(effects(&added), expected);
            relations.push((blocker, *added.object()));
        }

        for ((blocker, relation), expected) in relations.into_iter().zip([
            vec![],
            vec![],
            vec![EventData::TaskUnblocked(TaskOfLane::of(&blocked))],
        ]) {
            let removed = relation.remove(blocker, &blocked, &mut facts.blockers);

            assert_eq!(effects(&removed), expected);
        }
    }
}
