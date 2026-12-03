use std::ffi::{OsStr, OsString};
use std::fs::{self, File};
use std::io::{ErrorKind, Read};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::thread;
use std::time::Duration;

use zeroize::Zeroizing;

use super::pulse::{Cookie, COOKIE_LENGTH};
use crate::voice::capture::worker::{wait_while_wanted, Unanswered};
use crate::voice::capture::OpenError;

const SYSTEM_SOCKET: &str = "/var/run/pulse/native";
const MACHINE_IDS: [&str; 3] = [
	"/etc/machine-id",
	"/var/lib/dbus/machine-id",
	"/usr/local/etc/machine-id",
];
const MACHINE_ID_LENGTH: usize = 32;

pub type Sockets = Arc<dyn Fn() -> Vec<PathBuf> + Send + Sync>;

pub struct Connector {
	sockets: Sockets,
	stuck: Mutex<Weak<()>>,
}

impl Connector {
	pub fn new(sockets: Sockets) -> Self {
		Self {
			sockets,
			stuck: Mutex::default(),
		}
	}

	pub fn connect(
		&self,
		patience: Duration,
		wanted: impl Fn() -> bool,
	) -> Result<UnixStream, OpenError> {
		let sockets = self.sockets.clone();
		self.connect_with(patience, wanted, move || connect(&sockets()))
	}

	fn connect_with(
		&self,
		patience: Duration,
		wanted: impl Fn() -> bool,
		connect: impl FnOnce() -> Result<UnixStream, OpenError> + Send + 'static,
	) -> Result<UnixStream, OpenError> {
		let failed = |reason: &str| Err(OpenError::Failed(reason.to_owned()));
		if self.stuck().upgrade().is_some() {
			return failed("the audio server still does not answer");
		}
		let (answer, answered) = channel();
		let connecting = Arc::new(());
		let unfinished = Arc::downgrade(&connecting);
		thread::Builder::new()
			.name("voice-connect".to_owned())
			.spawn(move || {
				let _connecting = connecting;
				let _ = answer.send(connect());
			})
			.map_err(|error| OpenError::Failed(error.to_string()))?;
		let unanswered = match wait_while_wanted(&answered, patience, wanted) {
			Ok(outcome) => return outcome,
			Err(unanswered) => unanswered,
		};
		*self.stuck() = unfinished;
		failed(match unanswered {
			Unanswered::TimedOut => "the audio server does not answer",
			Unanswered::Unwanted => "the recording already ended",
			Unanswered::Gone => "the connection attempt stopped",
		})
	}

	fn stuck(&self) -> MutexGuard<'_, Weak<()>> {
		self.stuck.lock().unwrap_or_else(PoisonError::into_inner)
	}
}

struct Identity {
	user: Option<u32>,
	machine: Option<String>,
	owner: fn(&Path) -> Option<u32>,
}

pub fn sockets() -> Vec<PathBuf> {
	socket_candidates(
		|name| std::env::var_os(name),
		Identity {
			user: owner(Path::new("/proc/self")),
			machine: machine_id(&MACHINE_IDS),
			owner,
		},
	)
}

fn connect(sockets: &[PathBuf]) -> Result<UnixStream, OpenError> {
	let mut refusal =
		OpenError::Failed("no local audio server answers".to_owned());
	for socket in sockets {
		match UnixStream::connect(socket) {
			Ok(stream) => return Ok(stream),
			Err(error) if error.kind() == ErrorKind::PermissionDenied => {
				refusal = OpenError::Blocked;
			}
			Err(_) => {}
		}
	}
	Err(refusal)
}

pub fn cookie() -> Zeroizing<Cookie> {
	cookie_at(pulseaudio::cookie_path_from_env().as_deref())
}

fn cookie_at(path: Option<&Path>) -> Zeroizing<Cookie> {
	let mut cookie = Zeroizing::new([0; COOKIE_LENGTH]);
	let read = path
		.and_then(|path| File::open(path).ok())
		.map(|mut file| file.read_exact(cookie.as_mut_slice()));
	match read {
		Some(Ok(())) => cookie,
		Some(Err(_)) | None => Zeroizing::new([0; COOKIE_LENGTH]),
	}
}

fn owner(path: &Path) -> Option<u32> {
	fs::metadata(path).ok().map(|path| path.uid())
}

fn machine_id(places: &[&str]) -> Option<String> {
	let read = |place: &&str| {
		let id = fs::read_to_string(place).ok()?;
		let id = id.lines().next()?.trim();
		let usable = id.len() <= MACHINE_ID_LENGTH
			&& !id.is_empty()
			&& id.bytes().all(|byte| byte.is_ascii_alphanumeric());
		usable.then(|| id.to_owned())
	};
	places.iter().find_map(read)
}

fn home_runtime_socket(
	env: impl Fn(&str) -> Option<OsString>,
	machine: &str,
	owner: fn(&Path) -> Option<u32>,
) -> Option<PathBuf> {
	let home = PathBuf::from(env("HOME")?);
	let classic = home.join(".pulse");
	let directory = if classic.is_dir() {
		classic
	} else {
		env("XDG_CONFIG_HOME")
			.map_or_else(|| home.join(".config"), PathBuf::from)
			.join("pulse")
	};
	let runtime = directory.join(format!("{machine}-runtime"));
	let owned_by_us = owner(&runtime)? == owner(&directory)?;
	owned_by_us.then(|| runtime.join("native"))
}

fn socket_candidates(
	env: impl Fn(&str) -> Option<OsString>,
	identity: Identity,
) -> Vec<PathBuf> {
	let env = |name: &str| env(name).filter(|value| !value.is_empty());
	if let Some(servers) = env("PULSE_SERVER") {
		return servers
			.as_bytes()
			.split(u8::is_ascii_whitespace)
			.filter_map(local_server)
			.collect();
	}
	let runtime =
		env("PULSE_RUNTIME_PATH").map(|path| Path::new(&path).join("native"));
	let session = env("XDG_RUNTIME_DIR")
		.map(|path| Path::new(&path).join("pulse/native"));
	let user = identity
		.user
		.map(|user| PathBuf::from(format!("/run/user/{user}/pulse/native")));
	let home = identity
		.machine
		.and_then(|id| home_runtime_socket(env, &id, identity.owner));
	runtime
		.into_iter()
		.chain(session)
		.chain(user)
		.chain(home)
		.chain([PathBuf::from(SYSTEM_SOCKET)])
		.collect()
}

fn local_server(server: &[u8]) -> Option<PathBuf> {
	let address = match server.iter().position(|byte| *byte == b'}') {
		Some(end) if server.starts_with(b"{") => &server[end + 1..],
		_ => server,
	};
	let path = address.strip_prefix(b"unix:").unwrap_or(address);
	path.starts_with(b"/")
		.then(|| PathBuf::from(OsStr::from_bytes(path)))
}

#[cfg(test)]
mod tests {
	use std::os::unix::net::UnixListener;
	use std::sync::mpsc;
	use std::time::Instant;

	use super::super::fake_server::TempDir;
	use super::*;

	const LONG_ENOUGH: Duration = Duration::from_secs(10);
	const QUIET: Duration = Duration::from_millis(150);

	fn variables<'a>(
		env: &'a [(&str, &str)],
	) -> impl Fn(&str) -> Option<OsString> + 'a {
		|name| {
			env.iter()
				.find(|(key, _)| *key == name)
				.map(|(_, value)| OsString::from(value))
		}
	}

	fn candidates(env: &[(&str, &str)], user: Option<u32>) -> Vec<PathBuf> {
		let identity = Identity {
			user,
			machine: None,
			owner,
		};
		socket_candidates(variables(env), identity)
	}

	fn home_candidates(
		home: &Path,
		env: &[(&str, &str)],
		owner: fn(&Path) -> Option<u32>,
	) -> Vec<PathBuf> {
		let home = home.to_str().expect("path");
		let identity = Identity {
			user: None,
			machine: Some("5f1c".to_owned()),
			owner,
		};
		socket_candidates(
			variables(&[&[("HOME", home)], env].concat()),
			identity,
		)
	}

	#[test]
	fn an_explicitly_chosen_local_server_is_the_only_candidate() {
		for server in ["unix:/tmp/pulse", "/tmp/pulse", "{5f1c}unix:/tmp/pulse"]
		{
			assert_eq!(
				candidates(
					&[
						("PULSE_SERVER", server),
						("XDG_RUNTIME_DIR", "/run/user/1"),
					],
					Some(1),
				),
				[PathBuf::from("/tmp/pulse")],
			);
		}
	}

	#[test]
	fn a_remote_server_is_never_replaced_by_the_local_one() {
		assert_eq!(
			candidates(
				&[
					("PULSE_SERVER", "tcp:192.0.2.1"),
					("XDG_RUNTIME_DIR", "/run/user/1"),
				],
				Some(1),
			),
			Vec::<PathBuf>::new(),
		);
	}

	#[test]
	fn local_servers_of_a_mixed_list_keep_their_order() {
		assert_eq!(
			candidates(&[("PULSE_SERVER", "unix:/a tcp:b unix:/c")], None),
			[PathBuf::from("/a"), PathBuf::from("/c")],
		);
	}

	#[test]
	fn the_usual_places_are_tried_from_the_most_specific_one() {
		assert_eq!(
			candidates(
				&[
					("PULSE_SERVER", ""),
					("PULSE_RUNTIME_PATH", "/pulse"),
					("XDG_RUNTIME_DIR", "/session"),
				],
				Some(1000),
			),
			[
				PathBuf::from("/pulse/native"),
				PathBuf::from("/session/pulse/native"),
				PathBuf::from("/run/user/1000/pulse/native"),
				PathBuf::from("/var/run/pulse/native"),
			],
		);
	}

	#[test]
	fn the_runtime_directory_in_the_home_is_tried_before_the_system() {
		let dir = TempDir::new("home-runtime");
		let home = dir.path();
		let config = home.join("config");
		let moved = [("XDG_CONFIG_HOME", config.to_str().expect("path"))];

		for (runtime, env) in [
			(".config/pulse/5f1c-runtime", [].as_slice()),
			("config/pulse/5f1c-runtime", &moved),
			(".pulse/5f1c-runtime", &moved),
		] {
			let runtime = home.join(runtime);
			fs::create_dir_all(&runtime).expect("runtime directory");

			assert_eq!(
				home_candidates(home, env, owner),
				[
					runtime.join("native"),
					PathBuf::from("/var/run/pulse/native"),
				],
			);
		}
	}

	#[test]
	fn a_runtime_directory_of_somebody_else_is_never_used() {
		let dir = TempDir::new("foreign-runtime");
		let system = [PathBuf::from("/var/run/pulse/native")];
		let config = dir.path().join(".config/pulse");
		fs::create_dir_all(config.join("5f1c-runtime")).expect("directory");

		let foreign = home_candidates(dir.path(), &[], |path| {
			Some(u32::from(path.ends_with("5f1c-runtime")))
		});
		let unknown = home_candidates(dir.path(), &[], |_| None);

		assert_eq!(foreign, system);
		assert_eq!(unknown, system);
	}

	#[test]
	fn the_owner_of_a_link_is_the_owner_of_its_target() {
		let dir = TempDir::new("owner");
		let link = dir.path().join("link");
		std::os::unix::fs::symlink("/", &link).expect("link");

		assert_eq!(owner(&link), owner(Path::new("/")));
		assert!(owner(&link).is_some());
		assert_eq!(owner(&dir.path().join("missing")), None);
	}

	#[test]
	fn the_machine_is_named_by_the_first_place_that_knows_it() {
		let dir = TempDir::new("machine-id");
		let place = |name: &str, content: &str| {
			let path = dir.path().join(name);
			fs::write(&path, content).expect("machine id");
			path.to_str().expect("path").to_owned()
		};
		let missing = dir.path().join("missing");
		let missing = missing.to_str().expect("path");
		let empty = place("empty", "\n");
		let path = place("path", "../../tmp\n");
		let long = place("long", &"a".repeat(MACHINE_ID_LENGTH + 1));
		let good = place("good", "5f1c\nother\n");
		let other = place("other", "beef\n");

		assert_eq!(
			machine_id(&[missing, &empty, &path, &long, &good, &other]),
			Some("5f1c".to_owned())
		);
		assert_eq!(machine_id(&[missing]), None);
	}

	#[test]
	fn a_server_that_does_not_answer_is_not_a_missing_microphone() {
		let dir = TempDir::new("dead-server");
		let dead = dir.path().join("dead");
		drop(UnixListener::bind(&dead).expect("listener"));

		let refusal = connect(&[dir.path().join("missing"), dead])
			.expect_err("nothing listens");

		assert!(matches!(refusal, OpenError::Failed(_)), "{refusal:?}");
		let refusal = connect(&[]).expect_err("nowhere to connect");
		assert!(matches!(refusal, OpenError::Failed(_)), "{refusal:?}");
	}

	#[test]
	fn a_server_that_never_accepts_is_not_waited_for_forever() {
		let connector = Connector::new(Arc::new(Vec::new));
		let (recover, recovered) = mpsc::channel::<()>();
		let (client, _server) = UnixStream::pair().expect("socket pair");

		let hung = connector.connect_with(
			QUIET,
			|| true,
			move || {
				let _ = recovered.recv();
				Ok(client)
			},
		);
		assert!(matches!(hung, Err(OpenError::Failed(_))), "{hung:?}");

		let again = connector.connect_with(
			LONG_ENOUGH,
			|| true,
			|| Err(OpenError::Busy),
		);
		assert!(matches!(again, Err(OpenError::Failed(_))), "{again:?}");

		drop(recover);
		let recovering = Instant::now();
		let mut connected = Err(OpenError::Busy);
		while connected.is_err() && recovering.elapsed() < LONG_ENOUGH {
			connected = connector.connect_with(
				LONG_ENOUGH,
				|| true,
				|| Ok(UnixStream::pair().expect("socket pair").0),
			);
		}
		assert!(connected.is_ok(), "{connected:?}");
	}

	#[test]
	fn a_session_that_ends_stops_waiting_for_the_server() {
		let connector = Connector::new(Arc::new(Vec::new));
		let (recover, recovered) = mpsc::channel::<()>();

		let connecting = Instant::now();
		let refusal = connector.connect_with(
			LONG_ENOUGH,
			|| false,
			move || {
				let _ = recovered.recv();
				Err(OpenError::Busy)
			},
		);

		assert!(matches!(refusal, Err(OpenError::Failed(_))), "{refusal:?}");
		assert!(connecting.elapsed() < LONG_ENOUGH / 2);
		drop(recover);
	}

	#[test]
	fn the_sockets_are_looked_up_for_every_connection() {
		let dir = TempDir::new("late-socket");
		let path = dir.path().join("native");
		let sockets = path.clone();
		let connector = Connector::new(Arc::new(move || {
			sockets
				.exists()
				.then(|| sockets.clone())
				.into_iter()
				.collect()
		}));
		assert!(connector.connect(LONG_ENOUGH, || true).is_err());

		let _listener = UnixListener::bind(&path).expect("listener");

		assert!(connector.connect(LONG_ENOUGH, || true).is_ok());
	}

	#[test]
	fn the_next_server_is_tried_when_one_is_missing() {
		let dir = TempDir::new("next-server");
		let alive = dir.path().join("alive");
		let _listener = UnixListener::bind(&alive).expect("listener");

		assert!(connect(&[dir.path().join("missing"), alive]).is_ok());
	}

	#[test]
	fn the_cookie_always_has_the_length_servers_insist_on() {
		let dir = TempDir::new("cookie");
		let whole = dir.path().join("whole");
		let short = dir.path().join("short");
		fs::write(&whole, [7; COOKIE_LENGTH + 1]).expect("cookie");
		fs::write(&short, [7; 8]).expect("cookie");

		assert_eq!(*cookie_at(Some(&whole)), [7; COOKIE_LENGTH]);
		assert_eq!(*cookie_at(Some(&short)), [0; COOKIE_LENGTH]);
		assert_eq!(*cookie_at(None), [0; COOKIE_LENGTH]);
	}
}
