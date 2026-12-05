use nanobug_ui_model::reactive::*;
use std::{cell::Cell, sync::Arc};

#[test]
fn conditional_dependencies_and_unchanged_values_do_not_recompute() {
    let mut a = State::new(1);
    let mut b = State::new(2);
    let mut choose = State::new(true);
    let output = Computed::default();
    let count = Cell::new(0);
    let read = |a: &State<i32>, b: &State<i32>, choose: &State<bool>| {
        output
            .get(|cx| {
                count.set(count.get() + 1);
                Ok(*if *cx.state(choose) {
                    cx.state(a)
                } else {
                    cx.state(b)
                })
            })
            .unwrap()
    };
    let first = read(&a, &b, &choose);
    b.set(9).unwrap();
    a.set(1).unwrap();
    assert!(Arc::ptr_eq(&first, &read(&a, &b, &choose)));
    assert_eq!(count.get(), 1);
    choose.set(false).unwrap();
    assert_eq!(*read(&a, &b, &choose), 9);
    a.set(7).unwrap();
    assert_eq!(*read(&a, &b, &choose), 9);
    assert_eq!(count.get(), 2);
}

#[test]
fn batch_reads_reject_partial_state_and_nested_dependencies_stay_fresh() {
    let mut a = State::new(1);
    let mut b = State::new(2);
    let child = Computed::default();
    let parent = Computed::default();
    let read = |a: &State<i32>, b: &State<i32>| {
        parent.get(|cx| {
            let value = cx.computed(&child, |cx| Ok(cx.state(a) + cx.state(b)))?;
            Ok(*value * 2)
        })
    };
    assert_eq!(*read(&a, &b).unwrap(), 6);
    batch(|| {
        a.set(3).unwrap();
        assert_eq!(read(&a, &b), Err(Error::DuringBatch));
        b.set(5).unwrap();
    })
    .unwrap();
    assert_eq!(*read(&a, &b).unwrap(), 16);
}

#[test]
fn cycles_and_mutations_during_derivation_fail_without_poisoning_the_cache() {
    let derived = Computed::<i32>::default();
    let mut value = State::new(1);
    assert_eq!(
        derived.get(|cx| cx.computed(&derived, |_| Ok(1)).map(|n| *n)),
        Err(Error::Cycle)
    );
    assert_eq!(
        derived.get(|_| value.set(3).map(|_| 3)),
        Err(Error::DuringComputation)
    );
    assert_eq!(*value, 1);
    assert_eq!(*derived.get(|cx| Ok(*cx.state(&value))).unwrap(), 1);
}

#[test]
fn dropped_states_and_unwinding_edits_cannot_leave_a_falsely_valid_cache() {
    let derived = Computed::<i32>::default();
    {
        let value = State::new(1);
        derived.get(|cx| Ok(*cx.state(&value))).unwrap();
    }
    let mut value = State::new(8);
    assert_eq!(*derived.get(|cx| Ok(*cx.state(&value))).unwrap(), 8);
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut edit = value.edit().unwrap();
        *edit = 9;
        panic!("unwind test")
    }));
    assert_eq!(*derived.get(|cx| Ok(*cx.state(&value))).unwrap(), 9);
    for _ in 0..10_000 {
        let cell = State::new(1);
        let cache = Computed::default();
        cache.get(|cx| Ok(*cx.state(&cell))).unwrap();
    }
}
