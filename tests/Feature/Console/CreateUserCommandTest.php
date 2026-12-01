<?php

use App\Models\User;
use Illuminate\Support\Facades\Hash;

test('user:create prompts for the password with hidden input by default', function () {
    $this->artisan('user:create', ['--name' => 'Ops', '--email' => 'ops@example.com', '--admin' => true])
        ->expectsQuestion('Password (input hidden)', 'StrongPass123!')
        ->doesntExpectOutputToContain('shell history')
        ->assertSuccessful();

    $user = User::query()->where('email', 'ops@example.com')->firstOrFail();

    expect(Hash::check('StrongPass123!', $user->password))->toBeTrue()
        ->and($user->is_admin)->toBeTrue()
        ->and($user->hasVerifiedEmail())->toBeTrue();
});

test('user:create warns when the password is passed on the command line', function () {
    $this->artisan('user:create', [
        '--name' => 'Automation',
        '--email' => 'automation@example.com',
        '--password' => 'StrongPass123!',
        '--no-interaction' => true,
    ])
        ->expectsOutputToContain('shell history')
        ->assertSuccessful();

    expect(User::query()->where('email', 'automation@example.com')->exists())->toBeTrue();
});
