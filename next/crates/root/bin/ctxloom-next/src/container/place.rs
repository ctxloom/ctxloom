//! Where the agent of a role that runs in a container is put, for the start that is made in the daemon: the image of the program, and
//! the kind of login. The login itself is in the command's environment, never the daemon's, and is looked for by the command before it
//! asks anything.

use container_app::{Containers, Needs};
use words_v2::domain::Place;

use crate::messages::say;
use crate::session_making::Placing;

/// The kind of login that an agent in a container is given: the token of the person's plan. [inferred] A role cannot name another yet.
pub(crate) const PLAN_TOKEN: &str = "plan-token";

pub(crate) struct ContainerPlacing(pub Containers);

/// Containers that cannot be had here (her settings cannot be read): every role that needs one is refused with the reason.
pub(crate) struct NoContainers(pub String);

impl Placing for NoContainers {
    fn container(&self, _: &str) -> Result<Place, String> {
        Err(self.0.clone())
    }
}

impl Placing for ContainerPlacing {
    fn container(&self, program: &str) -> Result<Place, String> {
        let login = crate::programs::chosen().plan_token().to_owned();
        let ready = self.0.ready(&Needs {
            program: program.to_owned(),
            // The command looked for it. The daemon's environment is not where it is.
            token: (login, true),
        });
        let Some(image) = ready.image.filter(|_| ready.lacks.is_empty()) else {
            return Err(ready
                .lacks
                .iter()
                .map(|lack| say(&**lack))
                .collect::<Vec<_>>()
                .join("; "));
        };
        Ok(Place {
            image: image.id,
            login: PLAN_TOKEN.to_owned(),
            ..Place::default()
        })
    }
}
