pub(crate) const COUNT: usize = 11;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Absent,
    Missing,
    Asked,
    Loaded,
}

#[derive(Debug)]
pub(crate) struct Maps {
    states: [State; COUNT],
    requests: Vec<u32>,
}

impl Maps {
    pub(crate) fn new(images: &[Box<[u8]>; COUNT]) -> Self {
        Self {
            states: std::array::from_fn(|id| {
                if images[id].is_empty() {
                    State::Absent
                } else {
                    State::Missing
                }
            }),
            requests: Vec::with_capacity(COUNT),
        }
    }

    pub(crate) fn begin_frame(&mut self) {
        self.requests.clear();
    }

    pub(crate) fn want(&mut self, id: usize) {
        if self.states[id] == State::Missing {
            self.requests.extend(u32::try_from(id));
        }
    }

    pub(crate) fn requests(&self) -> &[u32] {
        &self.requests
    }

    pub(crate) fn asked(&mut self, id: usize) {
        self.states[id] = State::Asked;
    }

    pub(crate) fn load(&mut self, id: usize) {
        if let Some(state) = self.states.get_mut(id) {
            *state = State::Loaded;
        }
    }

    pub(crate) fn loaded(&self, id: usize) -> Option<usize> {
        (self.states[id] == State::Loaded).then_some(id)
    }

    pub(crate) fn clear(&mut self) {
        for state in &mut self.states {
            if *state != State::Absent {
                *state = State::Missing;
            }
        }
    }
}
