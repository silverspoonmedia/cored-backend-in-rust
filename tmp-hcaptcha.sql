update monolith.system_settings set value='true' where `key`='platform.hcaptcha.enabled';
select `key`, value from monolith.system_settings;
