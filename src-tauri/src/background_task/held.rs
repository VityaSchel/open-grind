pub fn held<T, Task>(
	begin: impl FnOnce() -> Option<Task>,
	work: impl FnOnce() -> T,
	end: impl FnOnce(Task),
) -> Option<T> {
	let task = begin()?;
	let done = work();
	end(task);
	Some(done)
}

#[cfg(test)]
mod tests {
	use std::cell::RefCell;

	use super::held;

	#[test]
	fn the_work_runs_only_inside_the_task_it_asked_for() {
		let steps = RefCell::new(Vec::new());
		let done = held(
			|| {
				steps.borrow_mut().push("begin");
				Some(7)
			},
			|| {
				steps.borrow_mut().push("work");
				"written"
			},
			|task| {
				assert_eq!(task, 7);
				steps.borrow_mut().push("end");
			},
		);
		assert_eq!(done, Some("written"));
		assert_eq!(*steps.borrow(), ["begin", "work", "end"]);
	}

	#[test]
	fn without_background_time_the_work_never_starts() {
		let steps = RefCell::new(Vec::new());
		let done = held(
			|| None::<usize>,
			|| steps.borrow_mut().push("work"),
			|_| steps.borrow_mut().push("end"),
		);
		assert_eq!(done, None);
		assert!(steps.borrow().is_empty());
	}
}
