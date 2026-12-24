//! Work on independent frames in parallel, with results in their order.

use std::collections::BTreeMap;
use std::io;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::{mpsc, Mutex};
use std::thread;

/// Take items from `next` until it returns none, `work` on up to `threads` of
/// them at once and pass every result to `consume` in the order of the items.
///
/// Each thread owns one `S`. At most `threads + 1` items and results exist at
/// any time. If `next` fails, the results of earlier items are still consumed.
/// A single thread is the calling one.
pub(super) fn in_order<T: Send, R: Send, S: Default>(
    threads: usize,
    mut next: impl FnMut() -> io::Result<Option<T>>,
    work: impl Fn(&mut S, T) -> R + Sync,
    mut consume: impl FnMut(R) -> io::Result<()>,
) -> io::Result<()> {
    if threads < 2 {
        let mut own = S::default();
        while let Some(item) = next()? {
            consume(work(&mut own, item))?;
        }
        return Ok(());
    }
    let (jobs, queue) = mpsc::channel();
    let queue = Mutex::new(queue);
    let (done, results) = mpsc::channel();
    let (queue, work) = (&queue, &work);
    thread::scope(move |scope| {
        for _ in 0..threads {
            let done = done.clone();
            scope.spawn(move || {
                let mut own = S::default();
                loop {
                    // The lock is released before the work begins.
                    let job = queue.lock().map(|queue| queue.recv());
                    let Ok(Ok((number, item))) = job else {
                        break;
                    };
                    let result = catch_unwind(AssertUnwindSafe(|| work(&mut own, item)));
                    if done.send((number, result)).is_err() {
                        break;
                    }
                }
            });
        }
        let mut waiting = BTreeMap::new();
        let (mut sent, mut consumed) = (0usize, 0usize);
        // What to return once every item has been consumed.
        let mut end = None;
        loop {
            while end.is_none() && sent - consumed <= threads {
                match next() {
                    Ok(Some(item)) => {
                        // Workers only stop when `jobs` is dropped.
                        let _ = jobs.send((sent, item));
                        sent += 1;
                    }
                    Ok(None) => end = Some(Ok(())),
                    Err(error) => end = Some(Err(error)),
                }
            }
            if consumed == sent {
                return end.unwrap_or(Ok(()));
            }
            let result = loop {
                if let Some(result) = waiting.remove(&consumed) {
                    break result;
                }
                let (number, result) = results.recv().map_err(io::Error::other)?;
                waiting.insert(number, result);
            };
            consumed += 1;
            consume(result.unwrap_or_else(|panic| resume_unwind(panic)))?;
        }
    })
}

#[cfg(test)]
mod tests {
    use super::in_order;
    use std::io;

    #[test]
    fn results_keep_the_order_of_the_items() {
        for threads in [0, 1, 2, 7] {
            for count in [0u64, 1, 2, 50] {
                let mut items = 0..count;
                let mut results = Vec::new();
                in_order(
                    threads,
                    || Ok(items.next()),
                    |calls: &mut u64, item| {
                        *calls += 1;
                        // Uneven work makes later items finish earlier.
                        (0..(item * 7919) % 1000).fold(item, |sum, x| sum ^ x ^ x)
                    },
                    |result| {
                        results.push(result);
                        Ok(())
                    },
                )
                .unwrap();
                assert_eq!(results, (0..count).collect::<Vec<_>>());
            }
        }
    }

    #[test]
    fn a_failing_source_still_delivers_earlier_results() {
        let mut items = 0;
        let mut results = Vec::new();
        let error = in_order(
            3,
            || {
                items += 1;
                if items > 5 {
                    return Err(io::Error::other("end of the good part"));
                }
                Ok(Some(items))
            },
            |_: &mut (), item| item * 2,
            |result| {
                results.push(result);
                Ok(())
            },
        )
        .unwrap_err();
        assert_eq!(error.to_string(), "end of the good part");
        assert_eq!(results, [2, 4, 6, 8, 10]);
    }

    #[test]
    fn a_failing_consumer_stops_the_workers() {
        let result = in_order(
            2,
            || Ok(Some(1)),
            |_: &mut (), item| item,
            |_| Err(io::Error::other("full")),
        );
        assert_eq!(result.unwrap_err().to_string(), "full");
    }

    #[test]
    #[should_panic(expected = "broken")]
    fn a_panicking_worker_does_not_hang_the_caller() {
        let mut items = 0..10;
        let _ = in_order(
            2,
            || Ok(items.next()),
            |_: &mut (), item| assert!(item != 3, "broken"),
            |()| Ok(()),
        );
    }
}
