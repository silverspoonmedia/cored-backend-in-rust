use laravel::auth::{Authenticatable, RememberToken};
use laravel::hash::PasswordHash;
use laravel::model::{Faker, IntoCreate, create, factory, model};
use laravel::time::Timestamp;

/// `App\Domain\Identity\Models\User`: `HasUuids`, so the key is a UUID v7 the model sets —
/// PHP's migration declares `uuid('id')->primary()` and nothing generates it for an insert.
#[model]
#[derive(Authenticatable)]
pub struct User {
    pub id: String,
    pub name: String,
    pub email: String,
    pub email_verified_at: Option<Timestamp>,
    #[serde(skip)]
    pub password: PasswordHash,
    #[serde(skip)]
    pub remember_token: Option<RememberToken>,
    /// The reader's stored preference; `SetLocale` ranks it above the SPA's header.
    pub locale: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

#[factory(User)]
pub struct UserFactory;

impl UserFactory {
    /// `definition()`: a random name and unique address, verified now, with `password` and a
    /// random remember token — the two values PHP's factory sets before its casts hash them.
    fn definition(fake: &mut Faker) -> impl IntoCreate<User> {
        create!(User {
            id: laravel::str::uuid7().to_string(),
            name: fake.name(),
            email: fake.unique().email(),
            email_verified_at: laravel::now(),
            password: "password",
            remember_token: RememberToken::from(laravel::str::random(10)),
        })
    }

    pub fn unverified(self) -> Self {
        self.state(|user, _| user.email_verified_at(None::<Timestamp>))
    }
}
