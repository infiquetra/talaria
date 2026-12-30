//! What a person sends into rooms: messages, stops, and the word to go on.
//!
//! A message has one id from the first try to the last one, and Hermes keeps one event for one
//! id. So a try that is made again never brings a second message. When an answer is lost, the log
//! of the room is read first, and the message goes out again only when it is not there. What can't
//! be sent comes back as words for the box of the room, and is sent again under the id that it had
//! while its text is the same.
//!
//! All of this goes on while the page is closed, because a message that was sent is sent. It waits
//! while there is no connection or another Hermes is in front.

use hermes_contract::generated::schemas::RoomEvent;
use sha2::{Digest, Sha256};

use super::facts::{
    About, ContinuedAnswer, Failure, LogAnswer, RoomKey, SentAnswer, StateAnswer, StoppedAnswer,
    number,
};
use super::{PAGE, PAUSES, RoomsEffect, Serials};

/// How long after a person sent a message it can still go out again by itself. After that it comes
/// back to the box: a message of long ago is not what somebody expects to be sent now.
const RESEND_MS: u64 = 300_000;

/// Hermes takes no longer message, in bytes.
pub(super) const LONGEST: usize = 64 * 1024;

/// The room on a Hermes. Two of them can have the same profile and the same id.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Place {
    pub(super) host: String,
    pub(super) key: RoomKey,
}

/// Which answer a message waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Sending(u64),
    /// The state of the room, to learn how far its log goes.
    State(u64),
    /// The log, from the number after `at` up to `end`.
    Log {
        serial: u64,
        at: u64,
        end: Option<u64>,
    },
    Pause(u64),
    /// Nothing, until something happens.
    Rest,
    /// It is in the room, as this event.
    There(u64),
}

/// A message on its way.
#[derive(Debug)]
struct Post {
    id: String,
    text: String,
    step: Step,
    sent_ms: u64,
    /// The end of the log when it was sent. It can only be after that.
    after: u64,
    /// The room that it is for. One that was made anew is another one.
    room: About,
    /// An answer was lost, so it can be there.
    is_unknown: bool,
    /// The members were told to stop after it was sent.
    is_stopped: bool,
    tries: usize,
    /// Why Hermes did not take it, while the log is looked at to be sure.
    verdict: Option<String>,
}

/// A stop that Hermes has not answered yet. It keeps its id, so it can be asked for again.
#[derive(Debug)]
struct Stop {
    id: String,
    serial: u64,
    is_pause: bool,
    tries: usize,
    /// It was sent before, and that answer was lost.
    is_again: bool,
}

/// Words that go back into the box of their room.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Back {
    pub number: u64,
    pub text: String,
}

/// Everything about one room.
#[derive(Debug)]
struct Desk {
    place: Place,
    name: String,
    post: Option<Post>,
    stop: Option<Stop>,
    go_on: Option<u64>,
    back: Option<Back>,
    /// The last message that came back, and the id it had.
    before: Option<(String, String)>,
    /// Why it came back. It stands there until something is sent.
    why: Option<String>,
}

/// What a message on its way looks like.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outgoing<'a> {
    pub text: &'a str,
    /// It is not known whether it arrived.
    pub is_unknown: bool,
    pub said: &'static str,
}

/// What came of something, apart from the requests that follow.
#[derive(Debug, Default)]
pub(super) struct News {
    pub(super) effects: Vec<RoomsEffect>,
    /// This room has changed.
    pub(super) changed: Option<RoomKey>,
    /// A sentence for the page, if that room is open.
    pub(super) note: Option<(RoomKey, String)>,
    /// A sentence for a person who does not look at that room.
    pub(super) tell: Option<(RoomKey, String)>,
}

impl News {
    fn add(&mut self, effect: RoomsEffect) {
        self.effects.push(effect);
    }
}

/// The rooms that something is sent to.
#[derive(Debug, Default)]
pub(super) struct Desks {
    all: Vec<Desk>,
    /// Where everything goes now.
    host: String,
    is_connected: bool,
    connection: u64,
    now_ms: u64,
    /// The beginning of every id of this run of Talaria.
    launch: String,
    ids: u64,
    backs: u64,
}

/// The id that Hermes writes into its log for the id of a message.
fn event_id(id: &str) -> String {
    let digest = Sha256::digest(id.as_bytes());
    let hex: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("user:{hex}")
}

impl Desks {
    pub(super) fn at(&mut self, host: &str, launch: &str, now_ms: u64) {
        self.now_ms = now_ms;
        if self.launch != launch {
            launch.clone_into(&mut self.launch);
        }
        if self.host != host {
            host.clone_into(&mut self.host);
            // It is told about the connection of this one next.
            self.is_connected = false;
        }
    }

    pub(super) fn host(&self) -> &str {
        &self.host
    }

    /// Whether anything is on its way.
    pub(super) fn is_busy(&self) -> bool {
        self.all.iter().any(|desk| {
            let is_out = |post: &Post| !matches!(post.step, Step::There(_));
            desk.post.as_ref().is_some_and(is_out) || desk.stop.is_some() || desk.go_on.is_some()
        })
    }

    fn new_id(&mut self, kind: &str) -> String {
        self.ids += 1;
        format!("talaria-{}-{kind}-{}", self.launch, self.ids)
    }

    fn find(&self, key: &RoomKey) -> Option<&Desk> {
        let is_here = |desk: &&Desk| desk.place.host == self.host && desk.place.key == *key;
        self.all.iter().find(is_here)
    }

    fn place_of(&mut self, about: &About) -> usize {
        let host = &self.host;
        let is_here = |desk: &Desk| desk.place.host == *host && desk.place.key == about.key;
        if let Some(place) = self.all.iter().position(is_here) {
            self.all[place].name.clone_from(&about.name);
            return place;
        }
        self.all.push(Desk {
            place: Place {
                host: self.host.clone(),
                key: about.key.clone(),
            },
            name: about.name.clone(),
            post: None,
            stop: None,
            go_on: None,
            back: None,
            before: None,
            why: None,
        });
        self.all.len() - 1
    }

    /// Why nothing new can go into this room now, because of what is on its way.
    pub(super) fn obstacle(&self, key: &RoomKey) -> Option<&'static str> {
        let desk = self.find(key)?;
        if desk.stop.is_some() {
            return Some("Hermes has not said yet whether it stopped the members.");
        }
        match desk.post.as_ref()? {
            Post {
                step: Step::There(_),
                ..
            } => None,
            post if post.is_unknown || post.verdict.is_some() => {
                Some("It is not known yet whether your last message arrived.")
            }
            _ => Some("Your last message is still on its way."),
        }
    }

    pub(super) fn is_stopping(&self, key: &RoomKey) -> bool {
        self.find(key).is_some_and(|desk| desk.stop.is_some())
    }

    pub(super) fn is_going_on(&self, key: &RoomKey) -> bool {
        self.find(key).is_some_and(|desk| desk.go_on.is_some())
    }

    pub(super) fn outgoing(&self, key: &RoomKey) -> Option<Outgoing<'_>> {
        let post = self.find(key)?.post.as_ref()?;
        let is_unknown = post.is_unknown && !matches!(post.step, Step::There(_));
        let said = match post.step {
            Step::There(_) => "",
            _ if is_unknown => {
                "It is not known whether this arrived. Talaria looks for it in the room, and sends it again only if it is not there."
            }
            _ => "On its way to Hermes…",
        };
        Some(Outgoing {
            text: &post.text,
            is_unknown,
            said,
        })
    }

    pub(super) fn back(&self, key: &RoomKey) -> Option<&Back> {
        self.find(key)?.back.as_ref()
    }

    pub(super) fn why(&self, key: &RoomKey) -> Option<&str> {
        self.find(key)?.why.as_deref()
    }

    /// The words are in the box now.
    pub(super) fn took_back(&mut self, number: u64) {
        for desk in &mut self.all {
            if desk.back.as_ref().is_some_and(|back| back.number == number) {
                desk.back = None;
            }
        }
    }

    /// Put words that are not sent back into the box.
    pub(super) fn give_back(&mut self, about: &About, text: String, why: String) {
        let place = self.place_of(about);
        self.backs += 1;
        let number = self.backs;
        self.all[place].hand_back(number, text, why);
    }

    pub(super) fn send(
        &mut self,
        about: &About,
        after: u64,
        text: String,
        serials: &mut Serials,
    ) -> RoomsEffect {
        let place = self.place_of(about);
        let held = self.all[place].before.take();
        let id = match held {
            Some((id, before)) if before == text => id,
            _ => self.new_id("room"),
        };
        let serial = serials.next();
        let desk = &mut self.all[place];
        desk.why = None;
        let effect = RoomsEffect::Send {
            serial,
            key: about.key.clone(),
            event_id: id.clone(),
            text: text.clone(),
        };
        desk.post = Some(Post {
            id,
            text,
            step: Step::Sending(serial),
            sent_ms: self.now_ms,
            after,
            room: about.clone(),
            is_unknown: false,
            is_stopped: false,
            tries: 0,
            verdict: None,
        });
        effect
    }

    pub(super) fn stop(&mut self, about: &About, serials: &mut Serials) -> RoomsEffect {
        let id = self.new_id("stop");
        let place = self.place_of(about);
        let desk = &mut self.all[place];
        if let Some(post) = &mut desk.post {
            post.is_stopped = true;
        }
        desk.stop_now(id, serials)
    }

    pub(super) fn go_on(
        &mut self,
        about: &About,
        discussion: String,
        serials: &mut Serials,
    ) -> RoomsEffect {
        let place = self.place_of(about);
        let serial = serials.next();
        self.all[place].go_on = Some(serial);
        RoomsEffect::Continue {
            serial,
            key: about.key.clone(),
            discussion,
        }
    }

    /// The connection came, went or is another one. What was on its way is looked for.
    pub(super) fn connection(
        &mut self,
        connection: Option<u64>,
        serials: &mut Serials,
    ) -> Vec<RoomsEffect> {
        let is_new =
            connection.is_some_and(|number| !self.is_connected || number != self.connection);
        self.is_connected = connection.is_some();
        self.connection = connection.unwrap_or(self.connection);
        if !is_new {
            return Vec::new();
        }
        let mut effects = Vec::new();
        for desk in &mut self.all {
            if desk.place.host == self.host {
                effects.extend(desk.look_again(true, serials));
            }
        }
        effects
    }

    /// Something happened in this room, or a person wants to know.
    pub(super) fn look(&mut self, key: &RoomKey, serials: &mut Serials) -> Vec<RoomsEffect> {
        if !self.is_connected {
            return Vec::new();
        }
        let host = &self.host;
        let is_here = |desk: &&mut Desk| desk.place.host == *host && desk.place.key == *key;
        match self.all.iter_mut().find(is_here) {
            Some(desk) => desk.look_again(false, serials),
            None => Vec::new(),
        }
    }

    /// Hermes says that these rooms have changed, or that any may have.
    pub(super) fn changed(
        &mut self,
        rooms: Option<&[String]>,
        serials: &mut Serials,
    ) -> Vec<RoomsEffect> {
        let keys: Vec<RoomKey> = self.all.iter().map(|desk| desk.place.key.clone()).collect();
        let is_named = |key: &&RoomKey| rooms.is_none_or(|rooms| rooms.contains(&key.room_id));
        let named = keys.iter().filter(is_named);
        named.flat_map(|key| self.look(key, serials)).collect()
    }

    /// A message that is in the room is shown by the room itself when `last` is as far. With no
    /// room open nothing is shown.
    pub(super) fn tidy(&mut self, open: Option<(&RoomKey, u64)>) {
        for desk in &mut self.all {
            if let Some(Post {
                step: Step::There(seq),
                ..
            }) = desk.post
            {
                let is_here = open
                    .is_some_and(|(key, _)| desk.place.key == *key && desk.place.host == self.host);
                if !is_here || open.is_some_and(|(_, last)| last >= seq) {
                    desk.post = None;
                }
            }
        }
        self.all.retain(|desk| {
            desk.post.is_some()
                || desk.stop.is_some()
                || desk.go_on.is_some()
                || desk.back.is_some()
                || desk.before.is_some()
                || desk.why.is_some()
        });
    }

    /// Run `with` on the desk that waits for this answer. Nothing if none does.
    fn answered(
        &mut self,
        waits: impl Fn(&Desk) -> bool,
        with: impl FnOnce(&mut Desk, &Now, &mut News),
    ) -> Option<News> {
        let desk = self.all.iter_mut().find(|desk| waits(desk))?;
        let now = Now {
            is_here: self.is_connected && desk.place.host == self.host,
            now_ms: self.now_ms,
            back: self.backs + 1,
        };
        let mut news = News::default();
        with(desk, &now, &mut news);
        if desk
            .back
            .as_ref()
            .is_some_and(|back| back.number == now.back)
        {
            self.backs = now.back;
        }
        Some(news)
    }

    pub(super) fn sent(
        &mut self,
        serial: u64,
        result: SentAnswer,
        serials: &mut Serials,
    ) -> Option<News> {
        self.answered(
            |desk| desk.is_at(Step::Sending(serial)),
            |desk, now, news| desk.sent(result, now, news, serials),
        )
    }

    pub(super) fn state(
        &mut self,
        serial: u64,
        result: StateAnswer,
        serials: &mut Serials,
    ) -> Result<News, StateAnswer> {
        if !self.all.iter().any(|desk| desk.is_at(Step::State(serial))) {
            return Err(result);
        }
        let news = self.answered(
            |desk| desk.is_at(Step::State(serial)),
            |desk, now, news| desk.state(result, now, news, serials),
        );
        Ok(news.unwrap_or_default())
    }

    pub(super) fn log(
        &mut self,
        serial: u64,
        result: LogAnswer,
        serials: &mut Serials,
    ) -> Result<News, LogAnswer> {
        let waits = |desk: &Desk| matches!(desk.post, Some(Post { step: Step::Log { serial: held, .. }, .. }) if held == serial);
        if !self.all.iter().any(waits) {
            return Err(result);
        }
        let news = self.answered(waits, |desk, now, news| {
            desk.log(result, now, news, serials);
        });
        Ok(news.unwrap_or_default())
    }

    /// A pause is over.
    pub(super) fn again(&mut self, serial: u64, serials: &mut Serials) -> Option<News> {
        self.answered(
            |desk| {
                let is_stop = |stop: &Stop| stop.is_pause && stop.serial == serial;
                desk.is_at(Step::Pause(serial)) || desk.stop.as_ref().is_some_and(is_stop)
            },
            |desk, now, news| {
                if !desk.is_at(Step::Pause(serial)) {
                    // Without a connection it is asked for again when there is one.
                    let id = desk.stop.as_ref().filter(|_| now.is_here);
                    let id = id.map(|stop| stop.id.clone());
                    news.effects.extend(id.map(|id| desk.stop_now(id, serials)));
                } else if now.is_here {
                    news.effects.extend(desk.look_again(false, serials));
                } else if let Some(post) = &mut desk.post {
                    post.step = Step::Rest;
                }
            },
        )
    }

    pub(super) fn stopped(
        &mut self,
        serial: u64,
        result: StoppedAnswer,
        serials: &mut Serials,
    ) -> Option<News> {
        self.answered(
            |desk| {
                let waits = |stop: &Stop| !stop.is_pause && stop.serial == serial;
                desk.stop.as_ref().is_some_and(waits)
            },
            |desk, _, news| desk.stopped(result, news, serials),
        )
    }

    pub(super) fn continued(&mut self, serial: u64, result: ContinuedAnswer) -> Option<News> {
        self.answered(
            |desk| desk.go_on == Some(serial),
            |desk, _, news| {
                desk.go_on = None;
                let key = desk.place.key.clone();
                news.changed = Some(key.clone());
                let note = match result {
                    // The room itself says that it goes on.
                    Ok(()) => String::new(),
                    Err(refusal) => match refusal.failure {
                        Failure::Lost | Failure::TimedOut | Failure::Unreadable => {
                            "The answer was lost. Whether the discussion goes on shows here as soon as the room is read again."
                                .to_owned()
                        }
                        _ => format!("The discussion does not go on. {}", refusal.text()),
                    },
                };
                news.note = Some((key, note));
            },
        )
    }
}

/// What an answer meets.
struct Now {
    /// Requests can go to the Hermes of the room now.
    is_here: bool,
    now_ms: u64,
    /// The number of the next words that go back.
    back: u64,
}

impl Desk {
    fn is_at(&self, step: Step) -> bool {
        self.post.as_ref().is_some_and(|post| post.step == step)
    }

    fn hand_back(&mut self, number: u64, text: String, why: String) {
        let text = match self.back.take() {
            // The earlier words were written first.
            Some(earlier) => format!("{}\n\n{text}", earlier.text),
            None => text,
        };
        self.back = Some(Back { number, text });
        self.why = Some(why);
    }

    /// The message did not arrive.
    fn return_post(&mut self, why: String, now: &Now, news: &mut News) {
        let why = format!("Not sent. {why}");
        self.close_post(why, now, news);
    }

    /// The room is not there any more, and so nobody can say whether the message arrived.
    fn lose_room(&mut self, why: &str, now: &Now, news: &mut News) {
        let is_unknown = self.post.as_ref().is_some_and(|post| post.is_unknown);
        let first = if is_unknown {
            "It is not known whether this arrived."
        } else {
            "Not sent."
        };
        self.close_post(format!("{first} {why}"), now, news);
    }

    fn close_post(&mut self, why: String, now: &Now, news: &mut News) {
        let Some(post) = self.post.take() else {
            return;
        };
        self.before = Some((post.id, post.text.clone()));
        news.tell = Some((
            self.place.key.clone(),
            format!(
                "Your message to the group chat {} is in the box of that room again. {why}",
                self.name
            ),
        ));
        news.changed = Some(self.place.key.clone());
        self.hand_back(now.back, post.text, why);
    }

    fn look_state(&mut self, serials: &mut Serials) -> Option<RoomsEffect> {
        let post = self.post.as_mut()?;
        let serial = serials.next();
        post.step = Step::State(serial);
        Some(RoomsEffect::State {
            serial,
            key: self.place.key.clone(),
            with_disbanded: true,
        })
    }

    /// Look for a message whose answer is not known, and ask again for a stop. With `is_lost`
    /// nothing that is on its way can be trusted to come back.
    fn look_again(&mut self, is_lost: bool, serials: &mut Serials) -> Vec<RoomsEffect> {
        let mut effects = Vec::new();
        if is_lost {
            self.go_on = None;
        }
        if is_lost && let Some(stop) = &self.stop {
            let id = stop.id.clone();
            effects.push(self.stop_now(id, serials));
        }
        let Some(post) = &mut self.post else {
            return effects;
        };
        let is_due = match post.step {
            Step::There(_) => false,
            Step::Rest | Step::Pause(_) => true,
            Step::Sending(_) | Step::State(_) | Step::Log { .. } => is_lost,
        };
        if is_due {
            post.is_unknown |= matches!(post.step, Step::Sending(_));
            effects.extend(self.look_state(serials));
        }
        effects
    }

    fn wait(&mut self, now: &Now, news: &mut News, serials: &mut Serials) {
        let Some(post) = &mut self.post else {
            return;
        };
        let millis = PAUSES[post.tries.min(PAUSES.len() - 1)];
        post.tries += 1;
        let is_late = now.now_ms > post.sent_ms.saturating_add(RESEND_MS);
        if !now.is_here || is_late {
            post.step = Step::Rest;
            return;
        }
        let serial = serials.next();
        post.step = Step::Pause(serial);
        news.add(RoomsEffect::Pause { serial, millis });
    }

    fn sent(&mut self, result: SentAnswer, now: &Now, news: &mut News, serials: &mut Serials) {
        let Some(post) = &mut self.post else {
            return;
        };
        let refusal = match result {
            Ok(sent) => {
                self.arrived(sent.seq, now, news, serials);
                return;
            }
            Err(refusal) => refusal,
        };
        match &refusal.failure {
            // Nothing went out this time.
            Failure::NotConnected(_) if !post.is_unknown => {
                self.return_post(refusal.text(), now, news);
            }
            Failure::NotConnected(_) => self.wait(now, news, serials),
            Failure::NoMethod if !post.is_unknown => {
                self.return_post(refusal.text(), now, news);
            }
            Failure::Refused { .. } if refusal.was_not_taken && !post.is_unknown => {
                self.return_post(refusal.text(), now, news);
            }
            Failure::NoMethod | Failure::Refused { .. } => {
                // An earlier try can have arrived, or Hermes failed after it took the message.
                post.verdict = Some(refusal.text());
                self.ask_state(now, news, serials);
            }
            Failure::Lost => {
                post.is_unknown = true;
                self.wait(now, news, serials);
            }
            Failure::TimedOut | Failure::Unreadable => {
                post.is_unknown = true;
                post.tries += 1;
                self.ask_state(now, news, serials);
            }
        }
    }

    fn ask_state(&mut self, now: &Now, news: &mut News, serials: &mut Serials) {
        if now.is_here {
            news.effects.extend(self.look_state(serials));
        } else if let Some(post) = &mut self.post {
            post.step = Step::Rest;
        }
    }

    fn arrived(&mut self, seq: u64, now: &Now, news: &mut News, serials: &mut Serials) {
        news.changed = Some(self.place.key.clone());
        let Some(post) = &mut self.post else {
            return;
        };
        post.step = Step::There(seq);
        // Words that came back since then only waited for this one.
        self.why = None;
        // A stop that was asked for later counts for it too, whichever came first.
        if post.is_stopped && self.stop.is_none() {
            let id = format!("{}-stop", post.id);
            let stop = self.stop_now(id, serials);
            if now.is_here {
                news.add(stop);
            } else if let Some(stop) = &mut self.stop {
                stop.is_pause = true;
            }
        }
    }

    fn state(&mut self, result: StateAnswer, now: &Now, news: &mut News, serials: &mut Serials) {
        let Some(post) = &mut self.post else {
            return;
        };
        let answer = match result {
            Ok(answer) => answer,
            Err(failure) if failure.may_be_gone() => {
                let why = "Hermes does not have this room any more, or does not let you read it.";
                self.lose_room(why, now, news);
                return;
            }
            Err(_) => {
                self.wait(now, news, serials);
                return;
            }
        };
        let about = About::new(&self.place.key.profile, &answer.room);
        if about.is_disbanded {
            self.lose_room("This room was disbanded.", now, news);
            return;
        }
        if about.is_new_after(&post.room) {
            self.lose_room("Hermes has made this room anew.", now, news);
            return;
        }
        let at = post.after;
        self.ask_log(at, about.latest, now, news, serials);
    }

    /// Read on after `at`, or decide when the whole log was read.
    fn ask_log(
        &mut self,
        at: u64,
        end: Option<u64>,
        now: &Now,
        news: &mut News,
        serials: &mut Serials,
    ) {
        if end.is_some_and(|end| at >= end) {
            self.absent(now, news, serials);
            return;
        }
        let Some(post) = &mut self.post else {
            return;
        };
        let serial = serials.next();
        post.step = Step::Log { serial, at, end };
        news.add(RoomsEffect::Log {
            serial,
            key: self.place.key.clone(),
            since: at,
            limit: PAGE,
        });
    }

    fn log(&mut self, result: LogAnswer, now: &Now, news: &mut News, serials: &mut Serials) {
        let Some(post) = &mut self.post else {
            return;
        };
        let Step::Log { at, end, .. } = post.step else {
            return;
        };
        let Ok(page) = result else {
            self.wait(now, news, serials);
            return;
        };
        let own = event_id(&post.id);
        let is_own = |event: &&RoomEvent| event.event_id == own;
        if let Some(event) = page.events.iter().find(is_own) {
            self.arrived(number(event.seq), now, news, serials);
            return;
        }
        let last = page.events.iter().map(|event| number(event.seq)).max();
        let latest = number(page.latest_seq);
        match last.filter(|last| *last > at) {
            Some(last) => {
                let end = end.unwrap_or_default().max(latest);
                self.ask_log(last, Some(end), now, news, serials);
            }
            None if latest <= at => self.absent(now, news, serials),
            // There is more, and it was not sent. So nobody can say that the message is not there.
            None => self.wait(now, news, serials),
        }
    }

    /// The whole log was read, and the message is not in it.
    fn absent(&mut self, now: &Now, news: &mut News, serials: &mut Serials) {
        let Some(post) = &mut self.post else {
            return;
        };
        if let Some(why) = post.verdict.take() {
            self.return_post(why, now, news);
        } else if post.is_stopped {
            let why = "It had not arrived when the members were told to stop.";
            self.return_post(why.to_owned(), now, news);
        } else if now.now_ms > post.sent_ms.saturating_add(RESEND_MS) {
            let why = "It did not arrive, and it is some minutes old now.";
            self.return_post(why.to_owned(), now, news);
        } else {
            let serial = serials.next();
            post.step = Step::Sending(serial);
            news.add(RoomsEffect::Send {
                serial,
                key: self.place.key.clone(),
                event_id: post.id.clone(),
                text: post.text.clone(),
            });
        }
    }

    fn stop_now(&mut self, id: String, serials: &mut Serials) -> RoomsEffect {
        let serial = serials.next();
        let tries = self.stop.as_ref().map_or(0, |stop| stop.tries);
        let is_again = self.stop.is_some();
        self.stop = Some(Stop {
            id: id.clone(),
            serial,
            is_pause: false,
            tries,
            is_again,
        });
        RoomsEffect::Stop {
            serial,
            key: self.place.key.clone(),
            cancel_id: id,
        }
    }

    fn stopped(&mut self, result: StoppedAnswer, news: &mut News, serials: &mut Serials) {
        let key = self.place.key.clone();
        news.changed = Some(key.clone());
        let is_again = self.stop.as_ref().is_some_and(|stop| stop.is_again);
        let note = match result {
            // Then Hermes counts only what the earlier one left.
            Ok(_) if is_again => "Hermes was told to stop them, and has done it.".to_owned(),
            Ok(0) => "There was nothing left to stop.".to_owned(),
            Ok(1) => "Hermes stopped 1 turn.".to_owned(),
            Ok(count) => format!("Hermes stopped {count} turns."),
            Err(refusal) if refusal.failure.may_pass() => {
                if let Some(stop) = &mut self.stop
                    && let Some(millis) = PAUSES.get(stop.tries).copied()
                {
                    stop.tries += 1;
                    stop.is_pause = true;
                    stop.serial = serials.next();
                    let serial = stop.serial;
                    news.add(RoomsEffect::Pause { serial, millis });
                    return;
                }
                "It is not known whether Hermes got the word to stop. What stands above is what it says now."
                    .to_owned()
            }
            Err(refusal) => {
                if let Some(post) = &mut self.post {
                    post.is_stopped = false;
                }
                format!("The members were not stopped. {}", refusal.text())
            }
        };
        self.stop = None;
        news.note = Some((key, note));
    }
}
