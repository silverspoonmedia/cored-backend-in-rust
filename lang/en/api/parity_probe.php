<?php

// A probe surface for the parity harness itself, not for a user.
//
// Every session stores a `spa_locale` and every error reads it, but no public
// endpoint yet shows which locale a request resolved to: `SetLocale` runs after
// `auth:api`, so the one route that answers today is always English. This page
// answers the resolved locale in `:locale`, and `:count` as a plural string, so
// `tools/parity/cases/05-locale-resolution.yml` can prove that the resolver and
// the plural contract match before Identity lands.
return [
    'resolved' => 'The resolved locale is :locale.',
    'plural_one' => 'Only :count row.',
    'plural_many' => ':count rows.',
];
