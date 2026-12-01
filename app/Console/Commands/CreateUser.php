<?php

namespace App\Console\Commands;

use App\Models\User;
use Illuminate\Auth\Events\Verified;
use Illuminate\Console\Command;
use Illuminate\Support\Facades\Hash;
use Illuminate\Support\Facades\Validator;

class CreateUser extends Command
{
    protected $signature = 'user:create
                            {--name= : The name of the user}
                            {--email= : The email address}
                            {--password= : The password (insecure: visible in shell history and the process list; omit to be prompted)}
                            {--admin : Grant administrator privileges}';

    protected $description = 'Create a new user account';

    public function handle(): int
    {
        $name = $this->option('name') ?? $this->ask('Name');
        $email = $this->option('email') ?? $this->ask('Email address');
        $password = $this->option('password');

        if ($password !== null) {
            $this->warn('Passing --password exposes it in your shell history and the process list. Omit it to be prompted securely, and rotate this password after first login.');
        } else {
            $password = $this->secret('Password (input hidden)');
        }

        $isAdmin = $this->option('admin')
            || (! $this->option('no-interaction') && $this->confirm('Should this user be an administrator?', false));

        $validator = Validator::make(
            compact('name', 'email', 'password'),
            [
                'name' => ['required', 'string', 'max:255'],
                'email' => ['required', 'string', 'email', 'max:255', 'unique:users,email'],
                'password' => ['required', 'string', 'min:8'],
            ],
        );

        if ($validator->fails()) {
            foreach ($validator->errors()->all() as $error) {
                $this->error($error);
            }

            return self::FAILURE;
        }

        $user = User::query()->create([
            'name' => $name,
            'email' => $email,
            'password' => Hash::make($password),
            'is_admin' => $isAdmin,
        ]);

        if ($user->markEmailAsVerified()) {
            event(new Verified($user));
        }

        $this->info("User {$user->name} <{$user->email}> created successfully.");

        if ($isAdmin) {
            $this->info('Administrator privileges granted.');
        }

        return self::SUCCESS;
    }
}
